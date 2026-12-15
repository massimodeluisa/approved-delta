use super::{
    private,
    schema::{TABLES, insert, select},
    sqlite,
};
use crate::files::digest;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params_from_iter, types::ValueRef};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeSeed, Error as _, IgnoredAny, SeqAccess, Visitor},
};
use std::{
    borrow::Cow,
    fmt,
    io::{self, Write},
    path::Path,
    str,
};

const MAX_BYTES: usize = 64 * 1024 * 1024;
pub(super) const LIMIT: u64 = MAX_BYTES as u64;
const MAGIC: &str = "<!-- Approved Delta ledger v1 ";
const CHECKSUM_BYTES: usize = 64;
const HEADER_END: &str = " -->\n";
const HEADER: &str =
    "# Approved Delta ledger\n\nApproved Delta updates this file when the ledger changes.\n";
const DATA: &str = "\n## Ledger data\n\n```json\n";
const END: &str = "```\n";

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum Cell<'a> {
    Null,
    Integer(i64),
    Real {
        real: String,
    },
    #[serde(borrow)]
    Text(Cow<'a, str>),
    Blob {
        blob: Cow<'a, [u8]>,
    },
}

impl<'a> Cell<'a> {
    fn read(value: ValueRef<'a>) -> Result<Self> {
        Ok(match value {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(value) => Self::Integer(value),
            // Decimal text round-trips every SQLite real through Rust's float parser.
            ValueRef::Real(value) => Self::Real {
                real: value.to_string(),
            },
            ValueRef::Text(value) => Self::Text(Cow::Borrowed(str::from_utf8(value)?)),
            ValueRef::Blob(value) => Self::Blob {
                blob: Cow::Borrowed(value),
            },
        })
    }

    fn as_sql(&self) -> Result<ValueRef<'_>> {
        Ok(match self {
            Self::Null => ValueRef::Null,
            Self::Integer(value) => ValueRef::Integer(*value),
            Self::Real { real } => {
                let value: f64 = real.parse()?;
                ensure!(!value.is_nan(), "Invalid real in Markdown ledger");
                ValueRef::Real(value)
            }
            Self::Text(value) => ValueRef::Text(value.as_bytes()),
            Self::Blob { blob } => ValueRef::Blob(blob),
        })
    }
}

struct RowWidth(usize);

impl<'de> DeserializeSeed<'de> for RowWidth {
    type Value = Vec<Cell<'de>>;

    fn deserialize<D: serde::Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        decoder.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for RowWidth {
    type Value = Vec<Cell<'de>>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "exactly {} ledger columns", self.0)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
        let mut row = Vec::with_capacity(self.0);
        for index in 0..self.0 {
            row.push(
                values
                    .next_element()?
                    .ok_or_else(|| A::Error::invalid_length(index, &self))?,
            );
        }
        if values.next_element::<IgnoredAny>()?.is_some() {
            return Err(A::Error::invalid_length(self.0 + 1, &self));
        }
        Ok(row)
    }
}

pub(super) fn open(path: &Path) -> Result<(Connection, Vec<u8>)> {
    let bytes = private::read(path, LIMIT)?.context("The selected Markdown ledger is missing")?;
    let text = str::from_utf8(&bytes).context("The Markdown ledger is not UTF-8")?;
    let (header, body) = text
        .split_once('\n')
        .context("Invalid Markdown ledger header")?;
    let checksum = header
        .strip_prefix(MAGIC)
        .and_then(|value| value.strip_suffix(" -->"))
        .context("Unsupported Markdown ledger format")?;
    ensure!(
        digest(body.as_bytes()) == checksum,
        "The Markdown ledger has been modified"
    );
    let data = body
        .split_once(DATA)
        .and_then(|(_, data)| data.strip_suffix(END))
        .context("Invalid Markdown ledger data block")?;
    let mut db = sqlite::memory()?;
    let tx = db.transaction()?;
    restore(&tx, data)?;
    tx.commit()?;
    ensure!(render(&db)? == bytes, "Noncanonical Markdown ledger");
    Ok((db, bytes))
}

fn restore(db: &Connection, data: &str) -> Result<()> {
    // The v1 layout puts one JSON row on each line so untrusted rows can be checked incrementally.
    let mut lines = data.split_terminator('\n');
    ensure!(lines.next() == Some("{"), "Invalid Markdown ledger data");
    for (index, &(table, names)) in TABLES.iter().enumerate() {
        let separator = if index + 1 == TABLES.len() { "" } else { "," };
        let opening = format!("  \"{table}\": [");
        let line = lines
            .next()
            .and_then(|line| line.strip_prefix(&opening))
            .with_context(|| format!("Expected the {table} ledger table"))?;
        if line.strip_prefix(']') == Some(separator) {
            continue;
        }
        ensure!(line.is_empty(), "Invalid {table} ledger table");
        let mut insert = insert(db, table, names)?;
        let columns = insert.parameter_count();
        loop {
            let line = lines
                .next()
                .and_then(|line| line.strip_prefix("    "))
                .with_context(|| format!("Expected a row in the {table} ledger table"))?;
            let trailing_comma = line.ends_with(',');
            let text = line.strip_suffix(',').unwrap_or(line);
            let mut decoder = serde_json::Deserializer::from_str(text);
            let row = RowWidth(columns)
                .deserialize(&mut decoder)
                .with_context(|| format!("Invalid row in the {table} ledger table"))?;
            decoder.end()?;
            let values = row.iter().map(Cell::as_sql).collect::<Result<Vec<_>>>()?;
            insert
                .execute(params_from_iter(values))
                .with_context(|| format!("Restore the {table} ledger table"))?;
            if !trailing_comma {
                break;
            }
        }
        ensure!(
            lines.next().and_then(|line| line.strip_prefix("  ]")) == Some(separator),
            "Invalid end of the {table} ledger table"
        );
    }
    ensure!(
        lines.next() == Some("}") && lines.next().is_none(),
        "Unexpected data after the ledger tables"
    );
    Ok(())
}

pub(super) fn render(db: &Connection) -> Result<Vec<u8>> {
    let mut output = DocumentBytes(Vec::new());
    write!(output, "{MAGIC}{:0>CHECKSUM_BYTES$}{HEADER_END}", "")?;
    output.write_all(HEADER.as_bytes())?;
    render_summary(db, &mut output)?;
    render_tables(db, &mut output)?;
    output.finish()
}

fn render_summary(db: &Connection, body: &mut DocumentBytes) -> Result<()> {
    body.write_all(b"\n## Rules and decisions\n\n")?;
    let mut rules =
        db.prepare("SELECT topic, value, basis, receipt, scope FROM rule ORDER BY scope, topic")?;
    let mut rows = rules.query([])?;
    while let Some(row) = rows.next()? {
        write!(
            body,
            "- **{}** · **{}** · {} · {}",
            summary(row.get_ref(4)?, "—")?,
            summary(row.get_ref(0)?, "—")?,
            summary(row.get_ref(1)?, "Withdrawn")?,
            summary(row.get_ref(2)?, "—")?
        )?;
        let receipt = row.get_ref(3)?;
        if receipt != ValueRef::Null {
            write!(body, " · receipt {}", summary(receipt, "—")?)?;
        }
        body.write_all(b"\n")?;
    }

    body.write_all(b"\n## Recent receipts\n\n")?;
    let mut receipts =
        db.prepare("SELECT id, topic, old, value, reason FROM change ORDER BY id DESC LIMIT 100")?;
    let mut rows = receipts.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        writeln!(
            body,
            "- {id} · **{}** · {} → {} · {}",
            summary(row.get_ref(1)?, "—")?,
            summary(row.get_ref(2)?, "—")?,
            summary(row.get_ref(3)?, "—")?,
            summary(row.get_ref(4)?, "—")?
        )?;
    }
    Ok(())
}

fn render_tables(db: &Connection, body: &mut DocumentBytes) -> Result<()> {
    body.write_all(DATA.as_bytes())?;
    body.write_all(b"{\n")?;
    for (index, &(table, names)) in TABLES.iter().enumerate() {
        if index > 0 {
            body.write_all(b",\n")?;
        }
        write!(body, "  \"{table}\": [")?;
        let mut select = select(db, table, names)?;
        let columns = select.column_count();
        let mut rows = select.query([])?;
        let mut separator = "\n";
        while let Some(row) = rows.next()? {
            let cells = (0..columns)
                .map(|index| Cell::read(row.get_ref(index)?))
                .collect::<Result<Vec<_>>>()?;
            write!(body, "{separator}    ")?;
            serde_json::to_writer(&mut *body, &cells)?;
            separator = ",\n";
        }
        if separator != "\n" {
            body.write_all(b"\n  ")?;
        }
        body.write_all(b"]")?;
    }
    body.write_all(b"\n}\n")?;
    body.write_all(END.as_bytes())?;
    Ok(())
}

struct DocumentBytes(Vec<u8>);

impl DocumentBytes {
    fn finish(mut self) -> Result<Vec<u8>> {
        const CHECKSUM_END: usize = MAGIC.len() + CHECKSUM_BYTES;
        let body = self
            .0
            .get(CHECKSUM_END + HEADER_END.len()..)
            .context("Missing Markdown ledger body")?;
        let checksum = digest(body);
        let field = self
            .0
            .get_mut(MAGIC.len()..CHECKSUM_END)
            .context("Missing Markdown ledger checksum field")?;
        ensure!(
            checksum.len() == field.len(),
            "Invalid Markdown ledger checksum length"
        );
        field.copy_from_slice(checksum.as_bytes());
        Ok(self.0)
    }
}

impl Write for DocumentBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("The Markdown ledger exceeds 64 MiB"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn summary(value: ValueRef<'_>, missing: &str) -> Result<String> {
    let value = match value {
        ValueRef::Null => missing,
        ValueRef::Integer(value) => return Ok(value.to_string()),
        ValueRef::Real(value) => return Ok(value.to_string()),
        ValueRef::Text(value) => str::from_utf8(value)?,
        ValueRef::Blob(_) => "Binary value",
    };
    let mut escaped = String::new();
    for character in value.chars().take(512) {
        match character {
            '\n' | '\r' | '\t' => escaped.push(' '),
            character if character.is_control() => {}
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\\' | '#' | '[' | ']' | '*' | '_' | '~' | '`' | '!' | '|' => {
                escaped.push('\\');
                escaped.push(character);
            }
            character => escaped.push(character),
        }
    }
    Ok(escaped)
}

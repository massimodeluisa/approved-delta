use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, Statement, params_from_iter};

pub(super) const TABLES: &[(&str, &str)] = &[
    (
        "observation",
        "id,fingerprint,scope,topic,value,prior,session,host,signal,strength,at,origin",
    ),
    ("rule", "scope,topic,value,basis,at,receipt"),
    (
        "change",
        "id,scope,topic,old,old_basis,value,basis,at,evidence,reason",
    ),
    ("tally", "scope,topic,outcome,n"),
    ("pending", "session,scope,choices,at"),
    ("suggestion", "session,scope,choices,at"),
    ("projection", "scope,directory,digest,exclusion"),
    ("setting", "name,value"),
];

pub(super) fn insert<'a>(
    db: &'a Connection,
    table: &'static str,
    names: &'static str,
) -> Result<Statement<'a>> {
    let params = vec!["?"; names.split(',').count() + 1].join(",");
    let sql = format!("INSERT INTO {table}(rowid,{names}) VALUES({params})");
    db.prepare(&sql)
        .with_context(|| format!("Prepare writes to the {table} ledger table"))
}

pub(super) fn select<'a>(
    db: &'a Connection,
    table: &'static str,
    names: &'static str,
) -> Result<Statement<'a>> {
    let columns = db.prepare(&format!("SELECT * FROM {table} LIMIT 0"))?;
    ensure!(
        columns.column_names().eq(names.split(',')),
        "Unexpected columns in the {table} ledger table"
    );
    Ok(db.prepare(&format!("SELECT rowid,{names} FROM {table} ORDER BY rowid"))?)
}

pub(super) fn validate_tables(db: &Connection) -> Result<()> {
    let mut select = db.prepare(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' LIMIT ?",
    )?;
    let names = select
        .query_map([i64::try_from(TABLES.len() + 1)?], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        names.len() == TABLES.len()
            && TABLES
                .iter()
                .all(|(table, _)| names.iter().any(|name| name == table)),
        "Unexpected SQLite ledger schema"
    );
    Ok(())
}

pub(super) fn copy(source: &Connection, target: &Connection) -> Result<()> {
    for &(table, names) in TABLES {
        let mut select = select(source, table, names)?;
        let columns = select.column_count();
        let mut insert = insert(target, table, names)?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            let values = (0..columns)
                .map(|index| row.get_ref(index))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            insert.execute(params_from_iter(values))?;
        }
    }
    Ok(())
}

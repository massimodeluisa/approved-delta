use crate::{
    catalog,
    recognize::{Decision, decisions},
};
use jiff::civil::Date;
use std::collections::VecDeque;
const MESSAGES: usize = 16;
const ATTRIBUTED_LINES: usize = 64;

fn message(line: &str) -> Option<&str> {
    if line.len() > 3600 || line.starts_with(char::is_whitespace) {
        return None;
    }
    let line = line.strip_prefix("- ").unwrap_or(line);
    let text = line
        .strip_prefix("User: ")
        .or_else(|| line.strip_prefix("**User:** "))?;
    plain(text)
}

fn plain(text: &str) -> Option<&str> {
    let text = text.trim_end();
    (!text.is_empty()
        && !text.starts_with(['#', '>', '*', '-', '+'])
        && !text.starts_with(char::is_whitespace)
        && !text.contains(['`', '<', '>', '[', ']', '\\', '*', '"'])
        && !text.chars().any(char::is_control))
    .then_some(text)
}

fn allowed_heading(title: &str) -> bool {
    matches!(title, "Memory" | "MEMORY" | "History" | "Transcript")
        || title.len() == 10 && title.parse::<Date>().is_ok()
}

fn is_list_role(line: &str) -> bool {
    line.strip_prefix("- ").is_some_and(|line| {
        [
            "User",
            "Assistant",
            "System",
            "Tool",
            "Developer",
            "Bot",
            "Agent",
        ]
        .into_iter()
        .any(|role| {
            line.strip_prefix(role)
                .is_some_and(|rest| rest.starts_with(": "))
                || line
                    .strip_prefix("**")
                    .and_then(|line| line.strip_prefix(role))
                    .is_some_and(|rest| rest.starts_with(":** "))
        })
    })
}

#[derive(Default)]
struct UserSection<'a> {
    message: Option<(usize, &'a str)>,
    ambiguous: bool,
}

#[derive(Default)]
struct Parser<'a> {
    fence: Option<(u8, usize)>,
    comment: bool,
    frontmatter: bool,
    html: bool,
    blocked_depth: Option<usize>,
    user: Option<UserSection<'a>>,
    truncated: bool,
    messages: VecDeque<(usize, &'a str)>,
}

impl<'a> Parser<'a> {
    fn invalidate_user(&mut self) {
        if let Some(user) = &mut self.user {
            user.ambiguous = true;
        }
    }

    fn decision(&mut self, row: usize, message: &'a str) {
        if message.len() > 3600 {
            return;
        }
        if self.messages.len() == ATTRIBUTED_LINES {
            self.truncated = true;
            self.messages.pop_front();
        }
        self.messages.push_back((row, message));
    }

    fn finish_user(&mut self) {
        if let Some(UserSection {
            message: Some((row, message)),
            ambiguous: false,
        }) = self.user.take()
        {
            self.decision(row, message);
        }
    }

    fn heading(&mut self, depth: usize, title: &'a str) {
        if depth > 2 {
            self.invalidate_user();
        } else {
            self.finish_user();
        }
        if self.blocked_depth.is_some_and(|blocked| depth > blocked) {
            return;
        }
        self.blocked_depth = if depth == 2 && title == "User" {
            self.user = Some(UserSection::default());
            None
        } else if allowed_heading(title) {
            None
        } else {
            Some(depth)
        };
    }

    fn skip_syntax(&mut self, line: &str) -> bool {
        let line = line.trim_start();
        if self.frontmatter {
            self.frontmatter = !matches!(line.trim_end(), "---" | "...");
            return true;
        }
        if self.html {
            self.html = !line.starts_with("</");
            return true;
        }
        if let Some((marker, minimum)) = self.fence {
            let repeated = line.bytes().take_while(|b| *b == marker).count();
            if repeated >= minimum && line[repeated..].trim().is_empty() {
                self.fence = None;
            }
            return true;
        }
        if self.comment {
            self.comment = !line.contains("-->");
            return true;
        }
        if let Some((_, rest)) = line.split_once("<!--") {
            self.comment = !rest.contains("-->");
            self.invalidate_user();
            return true;
        }
        if line.starts_with('<') {
            self.html = !line.starts_with("</")
                && !line.ends_with("/>")
                && !line
                    .match_indices('<')
                    .any(|(at, _)| line[at..].starts_with("</"));
            self.invalidate_user();
            return true;
        }
        if let Some(marker @ (b'`' | b'~')) = line.as_bytes().first() {
            let repeated = line.bytes().take_while(|b| b == marker).count();
            if repeated >= 3 {
                self.fence = Some((*marker, repeated));
                self.invalidate_user();
                return true;
            }
        }
        false
    }
}

pub(super) type Turn<'a> = (usize, &'a str, Vec<Decision>);

// Treat role labels in examples, quotes and generated summaries as ordinary document text.
pub(super) fn parse(text: &str) -> (VecDeque<Turn<'_>>, bool) {
    let mut parser = Parser::default();
    let mut lines = text.lines().enumerate().peekable();
    let mut prior = "";
    while let Some((index, line)) = lines.next() {
        let next = lines.peek().map_or("", |(_, line)| *line);
        if index == 0 && line.trim_end() == "---" {
            parser.frontmatter = true;
            continue;
        }
        if !parser.skip_syntax(line) {
            let heading = line.trim_start();
            let hashes = heading.bytes().take_while(|b| *b == b'#').count();
            let underline = next.trim();
            let level = match underline.as_bytes().first() {
                Some(b'=') if underline.bytes().all(|b| b == b'=') => Some(1),
                Some(b'-') if underline.bytes().all(|b| b == b'-') => Some(2),
                _ => None,
            };
            if (1..=6).contains(&hashes)
                && let Some(title) = heading[hashes..].strip_prefix(' ')
            {
                parser.heading(hashes, title.trim_end());
            } else if let Some(depth) = level
                && !heading.is_empty()
            {
                parser.heading(depth, heading.trim_end());
                lines.next();
                prior = "";
                continue;
            } else if let Some(user) = &mut parser.user {
                if !line.trim().is_empty() {
                    match (user.message, plain(line)) {
                        (None, Some(body)) if message(line).is_none() => {
                            user.message = Some((index, body))
                        }
                        _ => user.ambiguous = true,
                    }
                }
            } else if [
                "Assistant:",
                "Tool:",
                "System:",
                "Agent:",
                "Bot:",
                "Developer:",
            ]
            .iter()
            .any(|role| heading.starts_with(role))
                && heading.trim_end().ends_with(':')
            {
                // A pasted transcript after an attributed introduction is not a new user turn.
                parser.blocked_depth = Some(2);
            } else if parser.blocked_depth.is_none()
                && let Some(body) = message(line)
                && ((prior.trim().is_empty() && next.trim().is_empty())
                    || is_list_role(line)
                        && (prior.trim().is_empty() || is_list_role(prior))
                        && (next.trim().is_empty() || is_list_role(next)))
            {
                parser.decision(index, body);
            }
        }
        prior = line;
    }
    if parser.fence.is_some() || parser.comment || parser.frontmatter || parser.html {
        return (VecDeque::new(), false);
    }
    parser.finish_user();
    let mut recognized = VecDeque::new();
    let mut turns = parser.messages.into_iter().rev();
    for (row, message) in turns.by_ref() {
        let items = decisions(message);
        if items.is_empty()
            || items.iter().any(|item| {
                item.universal
                    || catalog::fact(&item.key)
                    || item.key.starts_with("term:")
                    || item.key.starts_with("avoid:")
            })
        {
            continue;
        }
        recognized.push_front((row, message, items));
        if recognized.len() == MESSAGES {
            break;
        }
    }
    (recognized, parser.truncated || turns.len() > 0)
}

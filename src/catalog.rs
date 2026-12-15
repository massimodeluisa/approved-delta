use anyhow::{Result, bail};
pub(crate) const TOPICS: &[&str] = &[
    "packages",
    "rust-tests",
    "unit-tests",
    "browser-tests",
    "formatter",
    "indentation",
    "quotes",
    "headings",
    "spelling",
    "responses",
];
pub(crate) fn choices(key: &str) -> &'static [&'static str] {
    match key {
        "packages" | "scripts" => &["pnpm", "npm", "yarn", "bun"],
        "rust-tests" => &["cargo test", "nextest"],
        "unit-tests" => &["vitest", "jest", "mocha"],
        "browser-tests" => &["playwright", "cypress", "selenium", "puppeteer"],
        "formatter" => &["prettier", "biome", "oxfmt", "rustfmt"],
        "indentation" => &[
            "tabs",
            "spaces",
            "two spaces",
            "four spaces",
            "2 spaces",
            "4 spaces",
        ],
        "quotes" => &["single quotes", "double quotes"],
        "headings" => &["sentence case", "title case"],
        "spelling" => &[
            "british english",
            "american english",
            "us english",
            "uk english",
        ],
        "responses" => &[
            "english",
            "italian",
            "italiano",
            "inglese",
            "japanese",
            "ukrainian",
            "russian",
            "french",
            "german",
            "spanish",
            "portuguese",
        ],
        "language" => &[
            "rust",
            "go",
            "typescript",
            "swift",
            "javascript",
            "java",
            "ruby",
            "kotlin",
            "csharp",
            "php",
        ],
        _ => &[],
    }
}
pub(crate) fn canonical(value: &str) -> &str {
    match value {
        "italiano" => "italian",
        "inglese" => "english",
        "two spaces" => "2 spaces",
        "four spaces" => "4 spaces",
        "uk english" => "british english",
        "us english" => "american english",
        _ => value,
    }
}
pub(crate) fn fact(k: &str) -> bool {
    matches!(k, "codename" | "title")
}
pub(crate) fn display_text(key: &str, value: &str) -> Result<String> {
    if let Some(term) = key.strip_prefix("term:") {
        if crate::recognize::safe_name(term) && crate::recognize::safe_name(value) {
            return Ok(format!("For {term}, use the term \"{value}\"."));
        }
        bail!("Invalid local project term");
    }
    if let Some(avoid) = key.strip_prefix("avoid:") {
        // Older stores may contain a ban on a language no longer in the catalog.
        if (1..=24).contains(&avoid.len())
            && avoid.bytes().all(|b| b.is_ascii_lowercase())
            && value == "yes"
        {
            return Ok(format!("Do not use {} for implementation.", pretty(avoid)));
        }
        bail!("Unknown implementation constraint");
    }
    let valid = match key {
        "title" | "codename" => crate::recognize::safe_name(value),
        "commit-limit" => value.parse::<u8>().is_ok_and(|n| (20..=120).contains(&n)),
        name if !choices(name).is_empty() => choices(name).contains(&value),
        _ => value == "yes",
    };
    if !valid {
        bail!("Invalid preference value");
    }
    let label = match key {
        "sources" => "Prefer primary sources and check dates when research is requested.",
        "validation" => "Report what was actually tested and distinguish it from assumptions.",
        "visual-check" => "Check the rendered result when verifying a visual change.",
        "plain-prose" => "Write in complete, natural sentences and cut filler.",
        "changelog" => "Check whether the changelog needs an entry before a requested commit.",
        "preflight" => "Check test results before preparing a requested commit.",
        "comments-english" => "Use English in source comments.",
        "commits-english" => "Use English for commit messages.",
        "scripts" => "Use {} run for package scripts.",
        "packages" => "Use {} for JavaScript packages.",
        "rust-tests" if value == "nextest" => "Run Rust tests with cargo nextest run.",
        "rust-tests" => "Run Rust tests with {}.",
        "unit-tests" => "Use {} for unit tests.",
        "browser-tests" => "Use {} for browser tests.",
        "formatter" => "Format code with {}.",
        "indentation" => "Indent with {}.",
        "quotes" => "Use {} for string literals.",
        "headings" => "Write headings in {}.",
        "spelling" => "Use {} spelling in prose.",
        "responses" => "Reply in {}.",
        "commit-limit" => "Keep Git commit subjects at or below {} characters.",
        "reuse" => {
            "Check for an existing project solution before adding a dependency or abstraction."
        }
        "typecheck" => {
            "Skip typechecks unless the user explicitly requests one in the current task."
        }
        "commit-body" => "Write only the Git commit subject, without a body.",
        "commit-format" => "Use Conventional Commits for Git commit subjects.",
        "dashes" => "Avoid em dashes in prose.",
        "emoji" => "Omit emoji in prose.",
        "code-comments" => {
            "Explain non-obvious reasons in comments. Omit comments that restate code."
        }
        "concise" => "Keep replies concise.",
        "semicolons" => "Omit trailing semicolons in JavaScript and TypeScript.",
        "title" => "The project name is {}.",
        "codename" => "The project codename is {}.",
        "language" => "Use {} for implementation.",
        _ => bail!("Unrecognized preference type"),
    };
    if matches!(key, "spelling" | "responses" | "language") {
        return Ok(label.replace("{}", &pretty(value)));
    }
    Ok(label.replace("{}", value))
}

fn pretty(text: &str) -> String {
    let mut display = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !display.is_empty() {
            display.push(' ');
        }
        match word {
            "typescript" => display.push_str("TypeScript"),
            "javascript" => display.push_str("JavaScript"),
            "php" => display.push_str("PHP"),
            "csharp" => display.push_str("C#"),
            word => {
                let mut characters = word.chars();
                if let Some(first) = characters.next() {
                    display.extend(first.to_uppercase());
                    display.push_str(characters.as_str());
                }
            }
        }
    }
    display
}

pub(crate) fn relevant(key: &str, query: &str) -> bool {
    if let Some(term) = key.strip_prefix("term:") {
        return phrase(query, &term.to_lowercase());
    }
    if key == "unit-tests" && relevant("browser-tests", query) && !phrase(query, "unit") {
        return false;
    }
    if matches!(key, "packages" | "unit-tests")
        && rx!(r"\b(?:cargo|rust|rustup|rustfmt|nextest|crates?)\b").is_match(query)
        && !rx!(r"\b(?:node|npm|pnpm|yarn|bun|javascript|typescript|vitest|jest|mocha)\b")
            .is_match(query)
    {
        return false;
    }
    match key {
        "scripts" => rx!(
            r"(?-u:\b)(?:scripts?|bun run|npm run|pnpm run|yarn run|build|test|lint|",
            r"dev server)(?-u:\b)",
        )
        .is_match(query),
        "changelog" => rx!(
            r"(?-u:\b)(?:commits?|committa[a-zA-Z0-9_À-ž]*|changelog|",
            r"release notes)(?-u:\b)",
        )
        .is_match(query),
        "preflight" => {
            rx!(r###"(?-u:\b)(?:commits?|committa[a-zA-Z0-9_À-ž]*)(?-u:\b)"###).is_match(query)
        }
        "comments-english" => {
            rx!(r###"(?-u:\b)(?:code comments?|comments?|commenti)(?-u:\b)"###).is_match(query)
        }
        "commits-english" => {
            rx!(r###"(?-u:\b)(?:commits?|committa[a-zA-Z0-9_À-ž]*)(?-u:\b)"###).is_match(query)
        }
        "validation" => rx!(
            r"(?-u:\b)(?:test[a-zA-Z0-9_À-ž]*|fix|verify|verifica[a-zA-Z0-9_À-ž]*|",
            r"validate[a-zA-Z0-9_À-ž]*|check|debug|build|publish|release|deploy)(?-u:\b)",
        )
        .is_match(query),
        "visual-check" => rx!(
            r"(?-u:\b)(?:design|ui|ux|layout|mobile|desktop|website|landing|",
            r"screen[a-zA-Z0-9_À-ž]*|frontend|styling|css|visual)(?-u:\b)",
        )
        .is_match(query),
        "sources" => rx!(
            r"(?-u:\b)(?:search|research|look up|sources?|docs|browse|check online|",
            r"evidence|citations?|cerca[a-zA-Z0-9_À-ž]*|fonti)(?-u:\b)",
        )
        .is_match(query),
        "plain-prose" => rx!(
            r"(?-u:\b)(?:prose|copy|blog|journal|articles?|docs?|readme|write|writing|",
            r"draft|post|scrivi|articolo)(?-u:\b)",
        )
        .is_match(query),
        "packages" => rx!(
            r"(?-u:\b)(?:npm|pnpm|yarn|bun|node(?:\.js)?|js|javascript|typescript|",
            r"package(?:s|\.json)?|lockfile|install|installare|installa|",
            r"dipendenz[a-zA-Z0-9_À-ž]+|dependencies|dependency|add .*?library)(?-u:\b)",
        )
        .is_match(query),
        "rust-tests" => {
            rx!(r"\b(?:rust|cargo|crates?|nextest)\b").is_match(query)
                && rx!(r"\b(?:tests?|testing|nextest|specs?)\b").is_match(query)
        }
        "unit-tests" => {
            rx!(r"(?-u:\b)(?:unit|test|tests|testing|test suite|specs?|vitest|jest|mocha)(?-u:\b)",)
                .is_match(query)
        }
        "browser-tests" => rx!(
            r"(?-u:\b)(?:e2e|end.to.end|browser|playwright|cypress|selenium|puppeteer|",
            r"ui test)(?-u:\b)",
        )
        .is_match(query),
        "formatter" => {
            rx!(r"(?-u:\b)(?:format|formatting|formatter|prettier|biome|oxfmt|rustfmt)(?-u:\b)",)
                .is_match(query)
        }
        "indentation" => rx!(
            r"(?-u:\b)(?:code|format|formatting|indent[a-zA-Z0-9_À-ž]*|snippet|",
            r"function|component|javascript|typescript)(?-u:\b)",
        )
        .is_match(query),
        "quotes" => rx!(
            r"(?-u:\b)(?:code|format|quotes?|strings?|literal|snippet|javascript|",
            r"typescript)(?-u:\b)",
        )
        .is_match(query),
        "headings" => rx!(
            r"(?-u:\b)(?:heading[a-zA-Z0-9_À-ž]*|titl[a-zA-Z0-9_À-ž]*|headlines?|",
            r"headings?|readme|docs|article|blog|titoli?|",
            r"intestazion[a-zA-Z0-9_À-ž]+)(?-u:\b)",
        )
        .is_match(query),
        "spelling" => rx!(
            r"(?-u:\b)(?:copy|write|draft|readme|docs|article|blog|spelling|english|",
            r"rewrite|edit|prose)(?-u:\b)",
        )
        .is_match(query),
        "responses" => true,
        "commit-limit" => rx!(
            r"(?-u:\b)(?:commits?|committ[a-zA-Z0-9_À-ž]*|git subject|",
            r"git message)(?-u:\b)",
        )
        .is_match(query),
        "commit-body" => rx!(
            r"(?-u:\b)(?:commits?|committ[a-zA-Z0-9_À-ž]*|git subject|",
            r"git message)(?-u:\b)",
        )
        .is_match(query),
        "commit-format" => rx!(
            r"(?-u:\b)(?:commits?|committ[a-zA-Z0-9_À-ž]*|git subject|",
            r"git message)(?-u:\b)",
        )
        .is_match(query),
        "reuse" => rx!(
            r"(?-u:\b)(?:add|install|dependency|dependencies|new|library|abstraction|",
            r"helper|component|implement|wrapper|refactor|utility|componente|libreria|",
            r"dipendenz[a-zA-Z0-9_À-ž]+|aggiungi)(?-u:\b)",
        )
        .is_match(query),
        "typecheck" => rx!(
            r"(?-u:\b)(?:type.?check[a-zA-Z0-9_À-ž]*|tsc|typescript|test|verify|check|",
            r"validate|build|lint|verifica|compila)(?-u:\b)",
        )
        .is_match(query),
        "dashes" => rx!(
            r"(?-u:\b)(?:copy|write|draft|readme|docs|article|blog|rewrite|prose|edit|",
            r"post|message|email|scrivi|riscrivi)(?-u:\b)",
        )
        .is_match(query),
        "emoji" => rx!(
            r"(?-u:\b)(?:copy|write|draft|readme|docs|article|blog|rewrite|prose|edit|",
            r"post|message|email|scrivi|riscrivi)(?-u:\b)",
        )
        .is_match(query),
        "code-comments" => rx!(
            r"(?-u:\b)(?:code|comments?|implement|refactor|function|snippet|",
            r"commenti)(?-u:\b)",
        )
        .is_match(query),
        "concise" => true,
        "semicolons" => {
            rx!(r###"(?-u:\b)(?:javascript|typescript|tsx|jsx|js|ts|semicolons?)(?-u:\b)"###)
                .is_match(query)
        }
        "title" => rx!(r###"(?-u:\b)(?:name|called|branding|readme|project title|nome)(?-u:\b)"###)
            .is_match(query),
        "codename" => rx!(r###"(?-u:\b)(?:code.?name|internal name|nome in codice)(?-u:\b)"###)
            .is_match(query),
        "language" => implementation(query),
        key => key
            .strip_prefix("avoid:")
            .is_some_and(|language| implementation(query) || phrase(query, language)),
    }
}
fn implementation(text: &str) -> bool {
    rx!(
        r"\b(?:code|implement\w*|programm\w*|scripts?|tools?|software|write|",
        r"files?|build|tests?|cli|fix|develop\w*|library|package|install|solution|",
        r"progetto|codice|scrivi|aggiungi|crea|implementa|correggi)\b",
    )
    .is_match(text)
}
pub(crate) fn phrase(text: &str, word: &str) -> bool {
    let edge = |c: char| c.is_alphanumeric() || c == '_';
    !word.is_empty()
        && text
            .match_indices(word)
            .any(|(i, _)| !text[..i].ends_with(edge) && !text[i + word.len()..].starts_with(edge))
}

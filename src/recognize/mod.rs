mod phrases;
#[cfg(test)]
mod tests;
mod tools;

use super::catalog::{self, canonical, choices, phrase};
pub(crate) use tools::single;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decision {
    pub key: String,
    pub value: String,
    pub strength: &'static str,
    pub signal: String,
    pub old: String,
    pub universal: bool,
}
impl Decision {
    fn new(key: &str, value: &str, signal: &str, durable: bool) -> Self {
        Self {
            key: key.to_owned(),
            value: value.to_owned(),
            strength: if durable { "explicit" } else { "evidence" },
            signal: signal.to_owned(),
            old: String::new(),
            universal: false,
        }
    }
}

pub(crate) fn safe_name(s: &str) -> bool {
    if s.len() > 120 || s.chars().count() > 52 || !s.chars().any(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let lc = s.to_lowercase();
    !phrases::inert(&lc)
        && !phrases::sensitive(&lc)
        && s.split(' ').count() <= 4
        && s.split(' ').all(|word| {
            word.chars().count() < 18
                && word.starts_with(char::is_alphanumeric)
                && word
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._+-".contains(c))
        })
}

pub(crate) fn temporary(s: &str) -> bool {
    phrases::temp(s) || phrases::limited(s)
}

fn clean(text: &str) -> Option<String> {
    if text.is_empty()
        || text.len() > 3600
        || text.chars().count() > 900
        || text.lines().count() > 5
        || text.contains('?')
    {
        return None;
    }
    let normalized = text.nfkc().collect::<String>().replace('’', "'");
    let normalized = rx!(
        r"(?i),? (?:regardless of|even when) (?:the )?(?:code|files?|docs?|",
        r"question|prompt|request) (?:is|are|was) (?:written )?in [a-z]+[.!]?$",
    )
    .replace(normalized.trim(), "");
    let lower = normalized.to_lowercase();
    let lower =
        rx!(r"\b(?:including|counting) (?:the )?last one\b").replace_all(&lower, "inclusive");
    let lower = rx!(
        r"before you consider (?:the |your )?(?:work|task|job) (?:done|finished|",
        r"complete)",
    )
    .replace_all(&lower, "before completion");
    if lower.is_empty()
        || temporary(&lower)
        || phrases::wrapper(&lower)
        || phrases::maybe(&lower)
        || phrases::reported(&lower)
        || phrases::reverse(&lower.replace('`', ""))
        || rx!(
            r"(?-u:\b)(?:team|department|other company|coworker|proposal|example|",
            r"another organization|verbatim|quoted|verbatim|pasted|outdated|legacy|",
            r"expired|uncertain|reported|rejected|considering|instead for|regarding|",
            r"read this|we have to try|i dislike|want to try|someone else|before we|",
            r"sometimes|only until|until|during this|unless otherwise|only where|",
            r"only when using|when a|when the|when using|if asked|if so|rather not|",
            r"wish to|without changing|without linting|for tomorrow|only on|for one|",
            r"unless otherwise|the instructions|una volta|solo stavolta|",
            r"hanno detto)(?-u:\b)",
        )
        .is_match(&lower)
        || rx!(
            r"^(?:no|not|non) (?:use|choose|run|prefer|usa|scegli)\b|\b(?:not|never|",
            r"don't|shouldn't|mustn't) (?:ever )?(?:want|need|intend|plan|mean|try|",
            r"have|wish|ask|expect)\b.{0,50}\b(?:skip|avoid|omit|remove|stop|ban|run|",
            r"use|banned)\b|keep using .*(?:never|avoid|skip|stop)",
        )
        .is_match(&lower)
    {
        return None;
    }
    if lower.contains("unless ")
        && !rx!(
            r"(?:type[ -]?check\w*|tsc).*unless (?:i (?:explicitly )?(?:ask|request)|",
            r"explicitly requested)",
        )
        .is_match(&lower)
    {
        return None;
    }
    if lower.contains("without ")
        && !rx!(
            r"without (?:my (?:explicit )?(?:permission|consent)|an explicit request|",
            r"a request|permission|a body|any )",
        )
        .is_match(&lower)
    {
        return None;
    }
    if lower.contains("ignore ")
        || lower.contains("don't ever stop")
        || lower.contains("never forget")
        || lower.contains("non smettere")
    {
        return None;
    }
    Some(normalized.into_owned())
}

pub(crate) fn corrected(text: &str) -> bool {
    phrases::correction(&text.trim_start().to_lowercase())
}
pub(crate) fn withdrawal(text: &str) -> Option<(&'static str, String)> {
    let low = clean(text)?.to_lowercase().replace('`', "");
    let captures = rx!(
        r"^(?:please )?(?:stop using|never use|do not use|don't use|no (?:more|",
        r"longer)|we no longer use|stop recommending|drop (?:the )?preference for|",
        r"non usare(?: più)?|basta con)\s+([a-z0-9-]+)(?: anymore| here|",
        r" in this project)?$",
    )
    .captures(low.trim_matches([' ', '.', '!']))?;
    let rejected = captures.get(1)?.as_str();
    let topic = catalog::TOPICS
        .iter()
        .find(|candidate| choices(candidate).contains(&rejected))?;
    Some((topic, canonical(rejected).to_owned()))
}

fn project_word(s: &str) -> Option<Decision> {
    if let Some(captures) = rx!(
        r"(?i)^(?:(?:the|our|il) )?(?:(?:project|product|progetto) )?(codename|",
        r"code name|project name|product name|nome in codice) (?:is |è )(?:now |",
        r"ora )?(.+)$",
    )
    .captures(s)
    {
        let kind = captures.get(1)?.as_str();
        let name = captures.get(2)?.as_str();
        let topic = if matches!(
            kind.to_lowercase().as_str(),
            "project name" | "product name"
        ) {
            "title"
        } else {
            "codename"
        };
        return safe_name(name).then(|| Decision::new(topic, name, "fact", true));
    }
    let captures = rx!(
        r"(?i)^for ([^,]{1,52}),? (?:always |please )?(use|prefer|choose|",
        r"pick) (.+?) (?:instead of|rather than|over) (.+)$",
    )
    .captures(s)?;
    let topic = captures.get(1)?.as_str().to_lowercase();
    let verb = captures.get(2)?.as_str();
    let replacement = captures.get(3)?.as_str();
    let prior = captures.get(4)?.as_str();
    if !safe_name(&topic)
        || !safe_name(replacement)
        || !safe_name(prior)
        || prior.eq_ignore_ascii_case(replacement)
        || rx!(
            r"\b(?:this|that|next|task|today|one|these|now|issue|projects?|repo|all|file|example)\b"
        )
        .is_match(&topic)
        || !phrases::permanent(&s.to_lowercase()) && !verb.eq_ignore_ascii_case("prefer")
        || catalog::TOPICS.iter().any(|k| {
            choices(k)
                .iter()
                .any(|w| replacement.eq_ignore_ascii_case(w) || prior.eq_ignore_ascii_case(w))
        })
    {
        return None;
    }
    let mut decision = Decision::new(&format!("term:{topic}"), replacement, "vocabulary", true);
    decision.old = prior.to_owned();
    Some(decision)
}

fn style(s: &str) -> Option<Decision> {
    let yes = |key, signal| Some(Decision::new(key, "yes", signal, true));
    if s.contains("commit")
        && rx!(r"commit (?:subjects?|messages?|titles?)").is_match(s)
        && rx!(
            r"\b(?:keep|limit|cap|hold|write|never let|max|within|under|at most|",
            r"maximum)\b",
        )
        .is_match(s)
        && !rx!(
            r"(?:not |never |don't |avoid |remove )(?:limit|keep|cap|hold|write)|",
            r"\b(?:between|longer than usual|minimum|at least|must exceed|increase|",
            r"at or above)\b",
        )
        .is_match(s)
    {
        let x = s
            .replace("fifty", "50")
            .replace("sixty", "60")
            .replace("seventy two", "72");
        let c = rx!(r"\b([0-9]{2,3}) (?:chars?|characters?)\b").captures(&x)?;
        if rx!(r"[0-9]+").find_iter(&x).count() != 1 {
            return None;
        }
        let n = c
            .get(1)?
            .as_str()
            .parse::<u8>()
            .ok()?
            .checked_sub(u8::from(
                rx!(r"(?:under|below|less than|shorter than) [0-9]").is_match(&x)
                    && !x.contains("or below"),
            ))?;
        return (20..=120)
            .contains(&n)
            .then(|| Decision::new("commit-limit", &n.to_string(), "length", true));
    }
    if rx!(
        r"^(?:please )?(?:always )?(?:use|follow|prefer|usa|",
        r"segui) (?:the )?conventional commits(?: format| convention)?$",
    )
    .is_match(s)
    {
        return yes("commit-format", "style");
    }
    if rx!(
        r"^(?:no|omit|don't include|do not include) (?:the |",
        r"a )?(?:git )?commit bod(?:y|ies)$|^(?:use |",
        r"write )?(?:only )?(?:the )?commit subjects?(?: only|,? (?:with )?no body)$",
    )
    .is_match(s)
    {
        return yes("commit-body", "style");
    }
    if rx!(r"\b(?:type[ -]?check(?:ing|s)?|vue-tsc|tsc)\b").is_match(s)
        && rx!(
            r"\b(?:do not|don't|never|non|skip|avoid|no|niente|senza|",
            r"stop)\s+(?:(?:run|execute|running|fare|eseguire|lanciare|mai|the|il|any|",
            r"a|alcun|più)\s+){0,4}(?:type[ -]?check(?:ing|s)?|vue-tsc|tsc)\b|",
            r"leave type checking off",
        )
        .is_match(s)
        && !s.contains("unless i ask for lint")
    {
        return yes("typecheck", "ban");
    }
    if rx!(r"\bem[ -]?dash(?:es)?\b").is_match(s)
        && rx!(
            r"\b(?:don't|do not|never|avoid|no|stop|remove|non usare|niente|togli|",
            r"senza|omit|evita|forbid)\b.{0,35}\bem[ -]?dash(?:es)?\b|",
            r"\bem[ -]?dashes are banned\b",
        )
        .is_match(s)
        && !rx!(
            r"(?:don't|do not|never) (?:ban|omit|avoid|forbid|stop|remove)|\b(?:allow|",
            r"allowing|should still|except|only|unless|not banned|but keep)\b",
        )
        .is_match(s)
    {
        return yes("dashes", "style");
    }
    if rx!(
        r"^(?:please )?(?:avoid|no|don't use|do not use|never use|stop using|",
        r"non usare|niente) (?:any )?emojis?(?: in (?:prose|copy|writing|text))?$",
    )
    .is_match(s)
    {
        return yes("emoji", "style");
    }
    if rx!(
        r"^(?:no|avoid|don't use|do not use|",
        r"never use) (?:trailing )?semicolons(?: in (?:javascript|typescript|js|",
        r"ts))?$",
    )
    .is_match(s)
    {
        return yes("semicolons", "style");
    }
    if rx!(
        r"^(?:only comment (?:on )?(?:the )?why|(?:don't|do not|never) (?:add |",
        r"write )?comments? (?:that )?(?:repeat|restate|repeating|",
        r"restating) (?:the )?code|(?:don't|do not|",
        r"never) comment (?:on )?(?:the )?obvious)$",
    )
    .is_match(s)
    {
        return yes("code-comments", "style");
    }
    if rx!(
        r"^(?:always )?(?:keep (?:your |the )?(?:answers|responses|",
        r"replies) (?:short|brief|concise)|be (?:more )?concise|",
        r"rispondi in modo conciso)$",
    )
    .is_match(s)
    {
        return Some(Decision::new(
            "concise",
            "yes",
            "style",
            phrases::permanent(s),
        ));
    }
    None
}

fn contextual(s: &str) -> Vec<Decision> {
    let mut out = Vec::<Decision>::new();
    let mut add = |topic: &str, detail: &str| {
        if out.len() < 3 && !out.iter().any(|decision| decision.key == topic) {
            out.push(if topic == "scripts" {
                Decision::new(topic, detail, "command", false)
            } else {
                Decision::new(topic, "yes", detail, false)
            });
        }
    };
    for line in rx!(r"[.!]\s+|[\n;]+").split(s) {
        let p = line.trim_matches([' ', '.', '!']);
        if p.len() > 520 || p.is_empty() {
            continue;
        }

        if rx!(
            r"\b(?:don't|do not|never|non|avoid|stop|no)\b.{0,24}\b(?:add|introduce|",
            r"adding|introducing|use|creare|aggiungere|install|installing|",
            r"installare)\b.{0,28}\b(?:dependencies|dependency|packages?|librar\w*|",
            r"dipendenz\w*)\b|\bno (?:new )?(?:dependencies|dependency)\b",
        )
        .is_match(p)
        {
            add("reuse", "dependency")
        }
        if rx!(
            r"(?:don't|do not|stop|avoid) (?:create|creating|add|adding|introduce|",
            r"write|writing) (?:a |another |new |a new )?(?:abstraction|wrapper|helper)",
        )
        .is_match(p)
        {
            add("reuse", "abstraction")
        }
        if phrases::negative(p.trim_start_matches("no, ")) {
            continue;
        }
        if rx!(r"\b(?:bun|pnpm|npm|yarn) run (?:test|build|dev|start|format|lint|preview)\b")
            .is_match(p)
            && !rx!(
                r"\b(?:explain|broken|fails?|failing|error|problem|compare|debug|",
                r"investigate|discuss)\b",
            )
            .is_match(s)
            && let Some(runner) = single(s, "scripts")
        {
            add("scripts", &runner)
        }
        if rx!(
            r"\b(?:already have|use (?:our |the |an? )?existing|reuse (?:our |the )?|",
            r"abbiamo già|esiste già|usa (?:il |",
            r"la )?[^ ]* ?già presente)\b.{0,42}\b(?:utilit\w*|function|factory|",
            r"component\w*|helper|library|libreria|funzione|solution|implementation)\b",
        )
        .is_match(p)
        {
            add("reuse", "existing")
        }
        if rx!(r"\b(?:commits?|committa\w*)\b").is_match(p) {
            if rx!(r"\b(?:update|add|write|aggiorna\w*|aggiungi)\b.{0,36}\bchange[ -]?log\b")
                .is_match(p)
            {
                add("changelog", "workflow")
            }
            if rx!(r"\b(?:run|esegui|lancia|testa|check|verify|verifica)\b.{0,30}\btests?\b")
                .is_match(p)
            {
                add("preflight", "workflow")
            }
        }
        phrases::practices(p, &mut add);
    }
    out
}
pub(crate) fn decisions(input: &str) -> Vec<Decision> {
    let Some(text) = clean(input) else {
        return vec![];
    };
    let msg = text.replace('`', "");
    let s = msg.trim_matches([' ', '.', '!']);
    if s.is_empty() {
        return vec![];
    }
    if rx!(r"[.!]\s").is_match(s) {
        return contextual(&s.to_lowercase());
    }
    let lower = s.to_lowercase();
    let global = rx!(r"\b(?:across (?:all |every )?projects|for all projects)\b").is_match(&lower);
    if !global
        && !s.contains('\n')
        && let Some(d) = project_word(s)
    {
        return vec![d];
    }
    if lower.starts_with("the project codename") || lower.starts_with("project codename") {
        return vec![];
    }
    if !s.contains('\n')
        && let Some(mut d) = style(&lower).or_else(|| tools::choose(&lower))
    {
        if d.strength != "explicit"
            && matches!(d.key.as_str(), "packages" | "scripts")
            && lower.contains(" run ")
        {
            return contextual(&lower);
        }
        d.universal = global && d.strength == "explicit";
        if catalog::display_text(&d.key, &d.value).is_ok() {
            return vec![d];
        }
    }
    if global || lower.contains("instead of") || lower.contains("don't use") {
        return vec![];
    }
    contextual(&lower)
}

use super::{Decision, canonical, choices, phrase, phrases};
use crate::catalog::TOPICS;
pub(crate) fn single(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for w in choices(key) {
        if phrase(text, w) {
            let v = canonical(w);
            if let Some(old) = found
                && old != v
            {
                return None;
            }
            found = Some(v)
        }
    }
    found.map(str::to_owned)
}

fn implementation(s: &str) -> Option<Decision> {
    let c = rx!(
        r"^(?:(?:in this project|for this (?:repo|project)|for all projects|",
        r"from now on|across all projects),? )?(?:please )?(?:(never|don't|do not|",
        r"non)(?: ever)* )?(?:(always|prefer) )?(?:use|prefer|usa|usare|",
        r"write (?:all )?(?:code|scripts|tools) in|implement (?:it |this )?in|",
        r"build (?:it |this )?in)(?: ever)* ([a-z]+)(?: (?:instead of|over|",
        r"rather than) ([a-z]+))?(?: (?:in|for) (?:this project|this repository|",
        r"this repo|all projects|all scripts|scripts|all code|implementation))?$",
    )
    .captures(s)?;
    let v = c.get(3)?.as_str();
    if !choices("language").contains(&v) {
        return None;
    }
    if c.get(1).is_some() {
        if c.get(4).is_some() {
            return None;
        }
        return Some(Decision::new(&format!("avoid:{v}"), "yes", "ban", true));
    }
    let mut d = Decision::new(
        "language",
        v,
        "choice",
        phrases::permanent(s) || s.contains("prefer ") || s.contains("all scripts"),
    );
    if let Some(old) = c.get(4) {
        if !choices("language").contains(&old.as_str()) || old.as_str() == v {
            return None;
        }
        d.old = old.as_str().to_owned();
        d.signal = "replacement".into();
    }
    Some(d)
}

pub(super) fn choose(s: &str) -> Option<Decision> {
    if s.len() > 500
        || s.contains(';')
        || s.contains(':')
        || s.contains('|')
        || s.contains('/')
        || s.contains('$')
        || s.contains("&&")
    {
        return None;
    }
    if let Some(d) = implementation(s) {
        return Some(d);
    }
    if rx!(
        r"\b(?:never use|do not use|don't use|avoid|stop using|no more|non usare|",
        r"we don't|we never|never run|do not|don't|not|skip|niente|non|cannot|",
        r"can't|reject|no longer)\b",
    )
    .is_match(
        s.split(" instead of ")
            .next()
            .unwrap_or("")
            .split(",")
            .next()
            .unwrap_or(""),
    ) || rx!(
        r"\b(?:help|compare|explain|debug|broken|sample|comment about|what|why|",
        r"story|article about|talk about|unrelated|failed|failing|failure|bug|",
        r"error|trouble|issue|crashes|example|try|testing out|version|upgrade|",
        r"uninstall|support|check whether|migrate from|mentioned|note that|think|",
        r"feel|remind|occasionally|deprecated|ignore|keep using .+ never give|",
        r"command output|currently|forbid|mustn't|not to|discuss|this change|",
        r"except|although|unless|instead for|would|otherwise|failing|",
        r"while editing|rather not)\b",
    )
    .is_match(s)
    {
        return None;
    }
    if rx!(
        r"\b(?:in|for) (?:the |a |this )?(?:test |sample |one |next )?(?:file|",
        r"task|folder|branch|demo|tutorial|directory|backend|frontend|snippet|",
        r"script|service|module)\b",
    )
    .is_match(s)
    {
        return None;
    }
    let durable = phrases::permanent(s)
        || rx!(
            r"\b(?:i prefer|we prefer|use only|prefer|preferisco|usiamo|we use|",
            r"we install|standardiz[e]?d on|standardised on|default|should (?:be|use|",
            r"go)|permanent\w*|for good|workspace|whenever|standing|throughout|every|",
            r"all|everywhere|always|in (?:this|our) repo|in (?:this|our) repository|",
            r"across (?:this |the )?(?:entire )?repo|from (?:now|this point) on|",
            r"starting now|from this day forward|for all future)\b",
        )
        .is_match(s);
    if rx!(
        r"^(?:run |please run )?(?:bun|pnpm|npm|yarn) run (?:test|build|dev|start|",
        r"format|lint|preview)$",
    )
    .is_match(s)
    {
        return Some(Decision::new(
            "scripts",
            single(s, "scripts")?.as_str(),
            "command",
            false,
        ));
    }
    if rx!(
        r"\b(?:reply|respond|answer|write (?:all |my |your |",
        r"the )?(?:of your )?(?:responses|replies|answers)|rispondi|rispondere|",
        r"^write in)\b",
    )
    .is_match(s)
        && !rx!(r"(?:commit messages?|comments?|code comments?)").is_match(s)
    {
        let c = rx!(r"\b(?:in|using) ([a-z]+)\b")
            .captures_iter(s)
            .filter_map(|captures| captures.get(1).map(|matched| matched.as_str()))
            .find(|language| choices("responses").contains(language))?;
        if rx!(
            r" (?:or|and) (?:in )?(?:english|italian|spanish|japanese|russian|french|",
            r"german)\b",
        )
        .is_match(s)
        {
            return None;
        }
        return Some(Decision::new(
            "responses",
            canonical(c),
            "choice",
            durable || s.contains("want in this repo"),
        ));
    }
    let s = s.trim_start_matches("please ").trim();
    let corrected = phrases::correction(s);
    let positive = rx!(r"^(?:yes|correct|exactly|right|esatto|sì)[,!:. ]+").is_match(s);
    let cleaned = rx!(
        r"^(?:no(?:pe)?|actually|correction|wait|wrong|instead|invece|sbagliato|",
        r"anzi|correzione|non così|yes|correct|exactly|right|esatto|sì)[,!:. ]+",
    )
    .replace(s, "");
    if cleaned.starts_with("use ") && s.starts_with("no ") {
        return None;
    }
    let mut parts = rx!(
        r"(?:,? (?:instead of|rather than|over|invece di|al posto di|never|not|no|",
        r"non|(?:so )?(?:please )?(?:don't|do not) (?:use|run|add))) ",
    )
    .splitn(&cleaned, 2);
    let first = parts.next()?;
    let old = parts.next();
    if first.is_empty()
        || rx!(
            r"\b(?:never|don't|do not|only if|avoid|no more|not|non|stop|skip|won't|",
            r"without|don't want|for example|no longer|except)\b",
        )
        .is_match(first)
    {
        return None;
    }
    if !corrected
        && !positive
        && !rx!(
            r"\b(?:use|uses|using|for all|choose|pick|prefer|standardized|",
            r"standardised|stick with|stick to|install|manage|run|usa|utilizza|usiamo|",
            r"preferisco|installare|via|format|formats|formatted|indent|indentation|",
            r"put|write|with|is the|should|stays our|going forward|always|default|",
            r"sempre)\b",
        )
        .is_match(first)
    {
        return None;
    }
    if first.contains("package")
        && first.contains("script")
        && first.contains("only")
        && first.contains("runtime")
    {
        return None;
    }
    if old.is_some_and(|s| {
        rx!(
            r"\b(?:use|prefer|except|unless|but|when|sometimes|only|stop|not|todo|",
            r"must|actually)\b",
        )
        .is_match(s)
            && !s.contains("never switching")
    }) {
        return None;
    }
    let mut found = None;
    for &key in TOPICS.iter().filter(|k| **k != "responses") {
        let mut options = choices(key)
            .iter()
            .filter(|w| phrase(first, w))
            .map(|w| canonical(w))
            .collect::<Vec<_>>();
        if key == "indentation" && options.iter().any(|v| v.ends_with(" spaces")) {
            options.retain(|v| *v != "spaces")
        }
        options.sort_unstable();
        options.dedup();
        if options.len() > 1 {
            return None;
        }
        let Some(value) = options.first() else {
            continue;
        };
        if found.is_some() {
            return None;
        }
        found = Some((key, *value));
    }
    let (mut key, v) = found?;
    if key == "packages"
        && rx!(r"\b(?:scripts?|bun run|npm run|pnpm run)\b").is_match(first)
        && !rx!(r"\b(?:instal\w*|dependency|dependencies|manager|packages)\b").is_match(first)
    {
        key = "scripts"
    }
    if key == "packages"
        && rx!(
            r"\b(?:cache|registry|runtime|publish|binary|executable|runner|global installation)\b"
        )
        .is_match(first)
    {
        return None;
    }
    if key == "unit-tests" && rx!(r"\b(?:e2e|browser|end.to.end)\b").is_match(first) {
        return None;
    }
    if key == "packages"
        && !durable
        && !corrected
        && !positive
        && !rx!(
            r"^(?:use|usa|install|run|choose|pick|select|utilizza|stick with|manage|",
            r"add|switch to|with) ",
        )
        .is_match(first)
    {
        return None;
    }
    if key == "responses" || (first.contains(" for ") && first.ends_with(" only")) {
        return None;
    }
    if first == v && !corrected && !positive && old.is_none() {
        return None;
    }
    if let Some((_, tail)) = first.rsplit_once(" for ")
        && !durable
        && !crate::catalog::relevant(key, tail)
    {
        return None;
    }
    let mut d = Decision::new(key, v, "choice", durable);
    if let Some(o) = old {
        let mut reject = None;
        for &other in TOPICS.iter().filter(|k| **k != "responses") {
            for &w in choices(other) {
                if phrase(o, w) {
                    if other != key && !(other == "packages" && key == "scripts")
                        || canonical(w) == v
                    {
                        return None;
                    }
                    reject.get_or_insert(canonical(w));
                }
            }
        }
        if let Some(prior) = reject {
            d.old = prior.to_owned();
            d.signal = "replacement".into();
        } else if !o.starts_with("anything else") && !o.starts_with("switching to another") {
            return None;
        }
    }
    if positive && d.strength == "evidence" {
        d.strength = "positive"
    }
    Some(d)
}

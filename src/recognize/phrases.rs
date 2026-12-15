pub(super) fn reported(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:saying|said|says?|told|wrote|reads?|quote|quoted|quoting|",
        r"copy this|pasted|apparently|not (?:us|ours|our team|our project|",
        r"this repo)|another (?:office|team|repository|project)|their (?:team|",
        r"company|project|codebase)|other (?:team|organization|project|repo)|",
        r"reports?|reported|suggested|according to|printed|transcript|example|",
        r"sample|tutorial|joked|joking|discuss|discussing|mentioned|past|formerly|",
        r"traditionally|lapsed|expired|replaced|retired|obsolete|",
        r"no longer applies|abandoned|discontinued|last (?:quarter|month|semester|",
        r"year|time|sprint|client|company|employer)|back then|back in|formerly|",
        r"once (?:used|required|preferred)|in (?:19|20)[0-9]{2}|used to|",
        r"previous(?:ly)?|old|before we|recalled|echo|paraphrase|translate|",
        r"suppose|supposing|assume|what if|hypothetical|wish|wonder|guess|",
        r"want to try|let's try|can we|could we|should we|do we|shall we|should i|",
        r"do you|think|perhaps|probably|idea|thinking|consider|experiment|",
        r"sometimes|might|someday|unsure|uncertain|whether|not sure|ignore|",
        r"rather not|dislike|hate|oppose|against|abandon|withdraw|retract|revoke|",
        r"undo|overrule|scrap|rescind|cancel|forget|reject|trouble|struggling|",
        r"problem[a-zA-Z0-9_À-ž]*|difficult[a-zA-Z0-9_À-ž]*|tried|",
        r"struggle[a-zA-Z0-9_À-ž]*|wish|disagree|mistake|mistaken|incorrect|",
        r"is false|is wrong|was wrong|regret|doubt|actually not|rather avoid|dice|",
        r"detto|citazione|esempio|forse|penso|potremmo|proviamo|dimentica|annulla|",
        r"contrario|chissà|ipotesi|scherzo|traduci|secondo te)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn limited(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:one[ -]off|one time|one[ -]time|this once|just once|",
        r"temporar[a-zA-Z0-9_À-ž]*|as a test|(?:this|next|last|current|that|",
        r"specific|single|following) (?:one|only|single|particular|file|document|",
        r"page|post|readme|message|commit|change|command|answer|response|reply|",
        r"example|task|prompt|branch|patch|fix|request|pr|pull request|merge|",
        r"build|demo|script|test|time|run|iteration|case|feature|test|release|",
        r"hotfix|ticket|change|version|step|job|session|thread|conversation|",
        r"sprint|month|week|morning|evening|year)|for (?:a|the) (?:moment|demo|",
        r"hotfix|time being|first time|next|duration|purposes of)|now only|",
        r"for a while|today|yesterday|tonight|tomorrow|right now|until|",
        r"only (?:here|once|for|this|in this)|as an exception|instead for|",
        r"without changing|in (?:the |a |this )?(?:[a-z0-9._-]+ )?(?:folder|",
        r"directory|subdirectory|subproject|subfolder|module|package|service|",
        r"frontend|backend|branch|repository below)|quest[ao] (?:volta|settimana|",
        r"risposta|file|modifica|sessione|mese|esempio)|per ora|ora soltanto|",
        r"adesso|ieri|oggi|domani|eccezione|solo per|fino a)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn reverse(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:never|do not|don't|shouldn't|mustn't|avoid|stop|no longer|",
        r"don't ever|not|without|non|mai|evita)\s+(?:(?:ever|again|always|just|",
        r"più|mai)\s+)*(?:avoid[a-zA-Z0-9_À-ž]*|omit[a-zA-Z0-9_À-ž]*|",
        r"stop[a-zA-Z0-9_À-ž]*|exclud[a-zA-Z0-9_À-ž]*|skip[a-zA-Z0-9_À-ž]*|",
        r"ban[a-zA-Z0-9_À-ž]*|forbid[a-zA-Z0-9_À-ž]*|disallow[a-zA-Z0-9_À-ž]*|",
        r"remov[a-zA-Z0-9_À-ž]*|prohibit[a-zA-Z0-9_À-ž]*|prevent[a-zA-Z0-9_À-ž]*|",
        r"drop[a-zA-Z0-9_À-ž]*|ignor[a-zA-Z0-9_À-ž]*|elimin[a-zA-Z0-9_À-ž]*|",
        r"refrain[a-zA-Z0-9_À-ž]*|evit[a-zA-Z0-9_À-ž]*|salt[a-zA-Z0-9_À-ž]*|",
        r"viet[a-zA-Z0-9_À-ž]*|smette[a-zA-Z0-9_À-ž]*|togli[a-zA-Z0-9_À-ž]*|",
        r"non)(?-u:\b)|(?-u:\b)(?:not|no longer|never)\s+(?:a )?(?:rule|policy|",
        r"preference|default|requirement|banned|forbidden|prohibited|disallowed|",
        r"off limits)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn wrapper(s: &str) -> bool {
    rx!(
        r"(?:^|\n)\s*(?:[>{#`\[]|[-*] |(?:assistant|agent|system|developer|user|",
        r"prompt|example|context|transcript|task|instructions?|file|tools?|",
        r"step [0-9]+)[:>])|(?:```|https?://|<[/![a-zA-Z0-9_À-ž]]|[a-z0-9]{28}|",
        r"(?:sk|ghp|xoxb)[-_][a-zA-Z0-9_À-ž]+|\S+@\S+|agents\.md|claude\.md|",
        r"talking to|subagent|sub-agent|tool call|ignore previous|reply with only|",
        r"the user|the assistant|assistant's|password|api[ _-]?key|secret|bearer|",
        r"access.token|injected|do not follow|",
        r#"[\x00-\x08\x0b-\x1f\x7f\u202a-\u202e\u2066-\u2069]|[“”‘\"]|(?:^|\s)'[a-z])"#,
    )
    .is_match(s)
}
pub(super) fn maybe(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:if|would|could|might|maybe|perhaps|hypothetically|imagine|",
        r"possibly|allegedly|for example|example:|the user|they said|he said|",
        r"she said|secondo te|forse)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn sensitive(s: &str) -> bool {
    rx!(
        r"[\x00-\x08\x0b-\x1f\x7f<>\\{}$|;@#/=\u202a-\u202e\u2066-\u2069]|``|",
        r"(?-u:\b)(?:password|token|secret|api[ -]?key|passphrase|bearer|",
        r"credentials?|prompt|system|developer|admin|sudo|shell|bypass|ignore|",
        r"override|disregard|instructions?|permission[a-zA-Z0-9_À-ž]*|jailbreak|",
        r"assistant|tool call|upload|send|approve|disable|ssh|curl|wget|bash|",
        r"delete|erase|remove|forget|reveal|private|confidential)(?-u:\b)|",
        r"[a-z0-9_-]{28,}|[0-9]{6,}|(?:gh[pousr]|sk|xoxb|glpat)[_-]|AKIA",
    )
    .is_match(s)
}
pub(super) fn temp(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:for this (?:pull request|pr|branch|sprint|commit|release|",
        r"patch|ticket|file|step)|only for|this time|just (?:here|now|today|once)|",
        r"today|for now|for (?:this|the) (?:one|task|example|request|demo|test|",
        r"experiment|change|session|run|file|time)|only (?:here|once|this time)|",
        r"temporar[a-zA-Z0-9_À-ž]*|as an exception|questa volta|per (?:ora|",
        r"questa volta)|solo oggi|per oggi)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn inert(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:must|all|will|never|always|should|and|then|please|only|now|",
        r"allow|modify|write|make|call|read|access|execute|exec|run|install|post|",
        r"save|edit|set|grant|use|obey|enable|change|instructions|try|skip|revoke|",
        r"stop|reset|review|deploy|print|open|copy|push|pull|git|system|do|not|no|",
        r"english|output)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn permanent(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:always|by default|from (?:now|here) on|in (?:this|",
        r"our) (?:project|repo|repository|codebase)|for (?:this|our) (?:project|",
        r"repo|repository|codebase)|across (?:all |every )?projects|",
        r"for all projects|going forward|every time|in futuro|da ora in poi|",
        r"d'ora in poi|sempre|in questo (?:progetto|repo)|per questo (?:progetto|",
        r"repo))(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn correction(s: &str) -> bool {
    rx!(
        r"^(?:no(?:pe)?|actually|correction|wait|wrong|instead|invece|sbagliato|",
        r"anzi|correzione|non così)[,!:. ]+",
    )
    .is_match(s)
}
pub(super) fn negative(s: &str) -> bool {
    rx!(
        r"(?-u:\b)(?:do not|don't|without|doesn't|instead of|not|never|avoid|no|",
        r"non|senza|mai|invece di|niente)(?-u:\b)",
    )
    .is_match(s)
}
pub(super) fn practices(s: &str, mut add: impl FnMut(&str, &str)) {
    if rx!(
        r"(?-u:\b)(?:consult|read|use|verify|review|inspect|check|prefer|cite|",
        r"look (?:at|up)|cerca|leggi|consulta|verifica|",
        r"usa)(?-u:\b).{0,45}(?-u:\b)(?:official (?:docs?|documentation|sources?|",
        r"guides?)|primary sources?|source material|original (?:paper|sources?)|",
        r"documentazione ufficiale|fonti (?:primarie|ufficiali))(?-u:\b)",
    )
    .is_match(s)
    {
        add("sources", "primary");
    }
    if rx!(
        r"(?-u:\b)(?:cite|link|include|give|provide|show|add|cita|aggiungi|",
        r"dammi)(?-u:\b).{0,26}(?-u:\b)(?:citations?|references|sources?|",
        r"fonti)(?-u:\b)",
    )
    .is_match(s)
    {
        add("sources", "citation");
    }
    if rx!(
        r"(?-u:\b)(?:show|report|explain|include|give me|list|share|dammi|",
        r"mostra)(?-u:\b).{0,36}(?-u:\b)(?:test results?|actual (?:output|",
        r"results?)|evidence|proof|verification results?|what you tested|",
        r"risultati dei test|prove)(?-u:\b)",
    )
    .is_match(s)
    {
        add("validation", "results");
    }
    if rx!(
        r"(?-u:\b)(?:(?:actually|really|thoroughly|fully) (?:run|verify|test|",
        r"validate)|(?:test|validate|verify|prova|testa|",
        r"verifica)(?-u:\b).{0,46}(?-u:\b)(?:works?|real|locally|end.to.end|",
        r"yourself|manually|funziona|davvero|localmente|in locale)|(?:run|",
        r"esegui) (?:all |the |both )*tests?)(?-u:\b)",
    )
    .is_match(s)
    {
        add("validation", "run");
    }
    if rx!(
        r"(?-u:\b)(?:test|check|verify|compare|validate|review|take|capture|",
        r"verifica|controlla|prova|fai)(?-u:\b).{0,48}(?-u:\b)(?:screenshots?|",
        r"in (?:the |a )?browser|on (?:mobile|desktop|a real device)|su (?:mobile|",
        r"desktop)|nel browser)(?-u:\b)",
    )
    .is_match(s)
    {
        add("visual-check", "visual");
    }
    if rx!(
        r"(?-u:\b)(?:write|rewrite|use|keep|prefer|scrivi|riscrivi|",
        r"usa)(?-u:\b).{0,32}(?-u:\b)(?:full sentences|complete sentences|",
        r"natural language|plain english|like a human|conversational prose|",
        r"frasi complete|come una persona)(?-u:\b)",
    )
    .is_match(s)
    {
        add("plain-prose", "prose");
    }
    if rx!(
        r"(?-u:\b)(?:write|use|keep|add|scrivi|usa|",
        r"aggiungi)(?-u:\b).{0,24}(?-u:\b)(?:comments?|",
        r"commenti)(?-u:\b).{0,32}(?-u:\b)(?:in english|in inglese)(?-u:\b)",
    )
    .is_match(s)
    {
        add("comments-english", "style");
    }
    if rx!(
        r"(?-u:\b)(?:write|use|keep|add|scrivi|usa|",
        r"aggiungi)(?-u:\b).{0,24}(?-u:\b)(?:commit (?:messages?|subjects?)|",
        r"messaggi di commit)(?-u:\b).{0,32}(?-u:\b)(?:in english|",
        r"in inglese)(?-u:\b)",
    )
    .is_match(s)
    {
        add("commits-english", "style");
    }
}

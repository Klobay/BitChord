//! Language tags, and what each service calls them.
use std::sync::RwLock;
static CHOSEN: RwLock<Option<String>> = RwLock::new(None);

/// Sets the language picked in settings; none follows the system's.
pub fn choose(tag: Option<String>) {
    *CHOSEN.write().unwrap() = tag.filter(|t| !t.is_empty());
}
pub fn system() -> String {
    for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(k) {
            let v = v.split('.').next().unwrap().to_string();
            if !v.is_empty() && v != "C" && v != "POSIX" { return v }
        }
    }
    SYSTEM.read().unwrap().clone().unwrap_or_else(|| "en".into())
}
static SYSTEM: RwLock<Option<String>> = RwLock::new(None);
/// What the system says its language is, where the environment doesn't.
pub fn set_system(tag: String) {
    *SYSTEM.write().unwrap() = Some(tag);
}
pub fn tag() -> String {
    normal(&CHOSEN.read().unwrap().clone().unwrap_or_else(system))
}
pub fn normal(raw: &str) -> String {
    let t = raw.trim().replace('_', "-").to_lowercase();
    if t.is_empty() { return "en".into() }
    if t.starts_with("zh") {
        let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
        return if !has(&["hans"]) && has(&["hant", "tw", "hk", "mo"]) { "zh-Hant" } else { "zh-Hans" }.into();
    }
    match t.split('-').next().unwrap() { "iw" => "he", "in" => "id", "ji" => "yi", b => b }.into()
}
pub fn yt_hl(tag: &str) -> String {
    match &*normal(tag) { "zh-Hant" => "zh-TW".into(), "zh-Hans" => "zh-CN".into(), t => t.into() }
}
pub fn yt_gl(tag: &str) -> &'static str {
    match &*normal(tag) { "zh-Hant" => "TW", "zh-Hans" => "SG", _ => "US" }
}
pub fn yt_search_gl(tag: &str) -> Option<&'static str> {
    normal(tag).starts_with("zh").then(|| yt_gl(tag))
}
pub fn accept(tag: &str) -> String {
    match &*normal(tag) {
        "zh-Hant" => "zh-TW,zh-Hant;q=0.9,zh;q=0.8,en-US;q=0.7,en;q=0.6".into(),
        "zh-Hans" => "zh-CN,zh-Hans;q=0.9,zh;q=0.8,en-US;q=0.7,en;q=0.6".into(),
        "en" => "en-US,en;q=0.9".into(),
        t => format!("{t},en-US;q=0.8,en;q=0.7"),
    }
}
pub fn wire(tag: &str) -> String {
    match &*normal(tag) { "zh-Hant" => "zh-TW".into(), "zh-Hans" => "zh-CN".into(), _ if tag.trim().is_empty() => "en".into(), _ => tag.trim().replace('_', "-") }
}
pub fn same(a: &str, b: &str) -> bool {
    let c = |t: &str| {
        let l = t.trim().replace('_', "-").to_lowercase();
        if l == "zh" { l } else { normal(&l) }
    };
    c(a) == c(b)
}

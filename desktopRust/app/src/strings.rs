//! Every sentence the app shows, in the chosen language.
use std::fmt::Display;
use std::sync::RwLock;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Str(pub u16);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Many(pub u16);
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rows(pub u16);
#[allow(dead_code)]
pub mod s {
    use super::{Many, Rows, Str};
    include!(concat!(env!("OUT_DIR"), "/strings.rs"));
}
/// What Settings offers: a tag and the language's own name.
pub const LANGUAGES: [(&str, &str); 21] = [
    ("", "System default"), ("en", "English"), ("de", "Deutsch"), ("es", "Español"), ("fa", "فارسی"), ("fr", "Français"), ("he", "עברית"),
    ("hi", "हिन्दी"), ("id", "Bahasa Indonesia"), ("it", "Italiano"), ("ja", "日本語"), ("ko", "한국어"), ("pl", "Polski"), ("pt", "Português"),
    ("ru", "Русский"), ("sv", "Svenska"), ("th", "ไทย"), ("tr", "Türkçe"), ("vi", "Tiếng Việt"), ("zh-Hans", "简体中文"), ("zh-Hant", "繁體中文"),
];
type Table = &'static [&'static str];
static NOW: RwLock<(&'static str, Table, Table)> = RwLock::new(("en", &[], &[]));

fn table(tag: &str) -> (&'static str, Table) {
    let (tag, blob) = s::BLOBS.iter().find(|b| b.0.eq_ignore_ascii_case(tag)).unwrap_or(&s::BLOBS[0]);
    let text = String::from_utf8(miniz_oxide::inflate::decompress_to_vec(blob).unwrap()).unwrap();
    (tag, Vec::leak(String::leak(text).split('\0').collect()))
}
/// Takes a language tag, or none for the system's.
pub fn choose(tag: &str) {
    bcore::locale::choose((!tag.is_empty()).then(|| tag.to_string()));
    let (tag, now) = table(&resolve(&bcore::locale::tag()));
    let mut n = NOW.write().unwrap();
    let english = if tag == "en" { now } else if n.2.is_empty() { table("en").1 } else { n.2 };
    *n = (tag, now, english);
}
fn resolve(tag: &str) -> String {
    let tag = if tag == "zh" { "zh-Hans" } else { tag };
    if s::BLOBS.iter().any(|b| b.0.eq_ignore_ascii_case(tag)) { return tag.into() }
    tag.split('-').next().unwrap().to_string()
}
fn at(i: u16) -> &'static str {
    let n = NOW.read().unwrap();
    match n.1.get(i as usize) { Some(t) if !t.is_empty() => t, _ => n.2.get(i as usize).copied().unwrap_or("") }
}
pub fn tr(k: Str) -> &'static str { at(k.0) }
pub fn trf(k: Str, args: &[&dyn Display]) -> String { filled(at(k.0), args) }
pub fn rows(k: Rows) -> Vec<&'static str> { at(k.0).split('\u{2}').skip(1).collect() }
/// A sentence that counts something, which is its first argument unless others are given.
pub fn many(k: Many, n: usize) -> String { manyf(k, n, &[&n]) }
pub fn manyf(k: Many, n: usize, args: &[&dyn Display]) -> String {
    let want = category(NOW.read().unwrap().0, n);
    let find = |w: &str| at(k.0).split('\u{1}').find_map(|f| f.split_once('=').filter(|f| f.0 == w).map(|f| f.1));
    filled(find(want).or(find("other")).unwrap_or(""), args)
}
/// A month's name in the language of the app, as it stands in a date.
pub fn month_name(m: u32) -> String {
    use chrono::Locale::*;
    let l = match NOW.read().unwrap().0 {
        "de" => de_DE, "es" => es_ES, "fa" => fa_IR, "fr" => fr_FR, "he" => he_IL, "hi" => hi_IN, "id" => id_ID, "it" => it_IT, "ja" => ja_JP, "ko" => ko_KR, "pl" => pl_PL,
        "pt" => pt_PT, "ru" => ru_RU, "sv" => sv_SE, "th" => th_TH, "tr" => tr_TR, "vi" => vi_VN, "zh-Hans" => zh_CN, "zh-Hant" => zh_TW, _ => en_US,
    };
    chrono::NaiveDate::from_ymd_opt(2000, m, 1).map(|d| d.format_localized("%B", l).to_string()).unwrap_or_default()
}
fn category(tag: &str, n: usize) -> &'static str {
    let few = (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
    match &tag[..2] {
        "ja" | "ko" | "zh" | "th" | "vi" | "id" => "other",
        "fr" | "hi" | "fa" => if n < 2 { "one" } else { "other" },
        "ru" => if n % 10 == 1 && n % 100 != 11 { "one" } else if few { "few" } else { "many" },
        "pl" => if n == 1 { "one" } else if few { "few" } else { "many" },
        "he" => match n { 1 => "one", 2 => "two", _ => "other" },
        _ => if n == 1 { "one" } else { "other" },
    }
}
/// `%1$s`, `%2$d`, `%s` and `%%`, as Android writes them.
fn filled(text: &str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut next = 0;
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out += &rest[..i];
        rest = &rest[i + 1..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let (n, skip) = if digits > 0 && rest[digits..].starts_with('$') { (rest[..digits].parse().unwrap_or(1) - 1, digits + 1) } else { next += 1; (next - 1, 0) };
        match rest[skip..].chars().next() {
            Some('s' | 'd') => { if let Some(a) = args.get(n) { out += &a.to_string() } rest = &rest[skip + 1..] }
            Some('%') if skip == 0 => { next -= 1; out.push('%'); rest = &rest[1..] }
            _ => { if skip == 0 { next -= 1 } out.push('%') }
        }
    }
    out + rest
}
/// The tag of the language shown now.
pub fn language() -> &'static str { NOW.read().unwrap().0 }

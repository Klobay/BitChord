//! Gathers the phone app's translations into one small file per language.
use std::{collections::{BTreeMap, HashSet}, fs, path::Path};

/// The languages on offer, and where each is found: the phone's folder, the shared player's, and the PC's own file.
const TAGS: [(&str, &str, &str); 20] = [
    ("en", "values", "values"), ("de", "values-de", "values-de"), ("es", "values-es", "values-es"), ("fa", "values-fa", "values-fa"),
    ("fr", "values-fr", "values-fr"), ("he", "values-he", "values-he"), ("hi", "values-hi", "values-hi"), ("id", "values-id", "values-id"),
    ("it", "values-it", "values-it"), ("ja", "values-ja", "values-ja"), ("ko", "values-ko", "values-ko"), ("pl", "values-pl", "values-pl"),
    ("pt", "values-pt", "values-pt"), ("ru", "values-ru", "values-ru"), ("sv", "values-sv", "values-sv"), ("th", "values-th", "values-th"),
    ("tr", "values-tr", "values-tr"), ("vi", "values-vi", "values-vi"), ("zh-Hans", "values-zh", "values-zh"),
    ("zh-Hant", "values-b+zh+Hant", "values-zh-rTW"),
];

fn main() {
    let root = Path::new("../..");
    let phone = root.join("app/src/main/res");
    let shared = root.join("sharedUi/src/commonMain/composeResources");
    let pc = root.join("desktopApp/src/main/resources/strings");
    let build = root.join("build.gradle.kts");
    println!("cargo:rerun-if-changed={}", build.display());
    let text = fs::read_to_string(&build).unwrap();
    // A release is named by its tag; any other build carries the phone app's version.
    println!("cargo:rerun-if-env-changed=BITCHORD_RELEASE");
    let named = std::env::var("BITCHORD_RELEASE").ok().filter(|v| !v.is_empty());
    let version = named.as_deref().or_else(|| text.split("extra[\"bitchordVersionName\"] = \"").nth(1).and_then(|t| t.split('"').next())).expect("the version, in build.gradle.kts");
    println!("cargo:rustc-env=BITCHORD_VERSION={version}");
    for p in ["src", "build.rs"] { println!("cargo:rerun-if-changed={p}") }
    let mut said = HashSet::new();
    words(Path::new("src"), &mut said);
    let mut names: Vec<String> = vec![];
    let mut out = String::new();
    let mut list = String::new();
    for (i, (tag, a, b)) in TAGS.iter().enumerate() {
        let mut all = BTreeMap::new();
        for f in [shared.join(b).join("strings.xml"), phone.join(a).join("strings.xml"), pc.join(format!("desktop-{tag}.xml"))] {
            println!("cargo:rerun-if-changed={}", f.display());
            if let Ok(text) = fs::read_to_string(&f) { read(&text, &mut all) }
        }
        if i == 0 {
            names = all.keys().filter(|k| said.contains(&k.to_uppercase())).cloned().collect();
            for (n, k) in names.iter().enumerate() {
                let kind = match all[k].chars().next() { Some('\u{1}') => "Many", Some('\u{2}') => "Rows", _ => "Str" };
                out += &format!("pub const {}: {kind} = {kind}({n});\n", k.to_uppercase());
            }
        }
        let blob = names.iter().map(|k| all.get(k).map_or("", |s| s.as_str())).collect::<Vec<_>>().join("\0");
        let small = miniz_oxide::deflate::compress_to_vec(blob.as_bytes(), 10);
        let dir = std::env::var("OUT_DIR").unwrap();
        fs::write(Path::new(&dir).join(format!("{tag}.bin")), small).unwrap();
        list += &format!("(\"{tag}\", include_bytes!(\"{tag}.bin\")), ");
    }
    out += &format!("pub static BLOBS: &[(&str, &[u8])] = &[{list}];\n");
    fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("strings.rs"), out).unwrap();
    icon(version);
}
/// Every word in capitals the program's own text has, to leave out what it never says.
fn words(dir: &Path, to: &mut HashSet<String>) {
    for f in fs::read_dir(dir).unwrap().flatten() {
        let p = f.path();
        if p.is_dir() { words(&p, to) } else if p.extension().is_some_and(|e| e == "rs") && !p.ends_with("icons.rs") {
            let text = fs::read_to_string(&p).unwrap();
            to.extend(text.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')).filter(|w| w.len() > 1).map(String::from));
        }
    }
}
fn read(xml: &str, to: &mut BTreeMap<String, String>) {
    let mut at = 0;
    while let Some(i) = xml[at..].find('<') {
        let from = at + i;
        let rest = &xml[from..];
        if rest.starts_with("<!--") {
            at = from + rest.find("-->").map_or(rest.len(), |e| e + 3);
            continue;
        }
        let kind = ["string-array", "string", "plurals"].into_iter().find(|k| rest[1..].starts_with(k) && rest[1 + k.len()..].starts_with([' ', '\n', '>']));
        let Some(kind) = kind else { at = from + 1; continue };
        let open = rest.find('>').unwrap();
        let Some(name) = attr(&rest[..open], "name") else { at = from + open; continue };
        if rest[..open].ends_with('/') { at = from + open; continue }
        let close = rest.find(&format!("</{kind}>")).unwrap();
        let body = &rest[open + 1..close];
        let value = match kind {
            "string" => plain(body),
            _ => {
                let many = kind == "plurals";
                let mut v = String::new();
                for item in body.split("<item").skip(1) {
                    let o = item.find('>').unwrap();
                    v.push(if many { '\u{1}' } else { '\u{2}' });
                    if many { v += &format!("{}=", attr(&item[..o], "quantity").unwrap()) }
                    v += &plain(&item[o + 1..item.find("</item>").unwrap()]);
                }
                v
            }
        };
        to.insert(name.replace('.', "_"), value);
        at = from + close;
    }
}
fn attr(tag: &str, name: &str) -> Option<String> {
    let from = tag.find(&format!("{name}=\""))? + name.len() + 2;
    Some(tag[from..].split('"').next()?.to_string())
}
/// Text as Android means it: XML entities, then its own escapes.
fn plain(raw: &str) -> String {
    let raw = raw.replace("<![CDATA[", "").replace("]]>", "");
    let mut out = String::new();
    let mut inside = false;
    let mut rest = raw.as_str();
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '<' if raw.contains("</") => inside = true,
            '>' if inside => inside = false,
            _ if inside => {}
            '&' => {
                let Some(end) = rest.find(';').filter(|e| *e < 10) else { out.push('&'); continue };
                let name = &rest[..end];
                let code = |s: &str, r| u32::from_str_radix(s, r).ok().and_then(char::from_u32);
                out.push(match name {
                    "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'',
                    n if n.starts_with("#x") => code(&n[2..], 16).unwrap_or('?'),
                    n if n.starts_with('#') => code(&n[1..], 10).unwrap_or('?'),
                    _ => '?',
                });
                rest = &rest[end + 1..];
            }
            c => out.push(c),
        }
    }
    while let Some(i) = out.find("\\u") {
        let Some(c) = out.get(i + 2..i + 6).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) else { break };
        out.replace_range(i..i + 6, &c.to_string());
    }
    out.replace("\\'", "'").replace("\\\"", "\"").replace("\\n", "\n")
}
/// The program's picture and name, as Windows shows them.
/// Asks for the heap Windows' own programs use, which hands back what was let go of.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType></windowsSettings></application>
</assembly>"#;
fn icon(version: &str) {
    println!("cargo:rerun-if-changed=../../desktopApp/packaging/icons/AppIcon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../../desktopApp/packaging/icons/AppIcon.ico").set("ProductName", "BitChord").set("FileDescription", "BitChord").set("ProductVersion", version).set("FileVersion", version).set_manifest(MANIFEST);
    r.compile().expect("the program's icon");
}

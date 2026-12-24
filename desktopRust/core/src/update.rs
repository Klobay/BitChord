//! Whether a newer version is out.
use crate::http;
use crate::yt::json::*;
use serde_json::Value;

const LATEST: &str = "https://api.github.com/repos/Klobay/BitChord/releases/latest";
#[derive(Clone, Debug, PartialEq)]
pub struct Update { pub version: String, pub url: String, pub notes: Option<String> }

pub fn look(current: &str) -> Option<Update> {
    let r = http::get(LATEST).header("Accept", "application/vnd.github+json").timeout(15).send().ok()?.ok().ok()?;
    newer(&r.json().ok()?, current, if cfg!(windows) { &["-windows-x64-setup.exe"] } else { &[".AppImage", "-linux-amd64.deb"] })
}
fn newer(release: &Value, current: &str, endings: &[&str]) -> Option<Update> {
    let version = release.s("tag_name")?;
    let version = version.strip_prefix('v').unwrap_or(&version);
    if !after(version, current) { return None }
    let url = endings.iter().find_map(|e| release.a("assets").iter()
        .find(|a| a.s("state").as_deref() == Some("uploaded") && a.s("name").is_some_and(|n| n.to_lowercase().ends_with(&e.to_lowercase())))?.s("browser_download_url"))?;
    Some(Update { version: version.into(), url, notes: release.s("body") })
}
/// One written `1.2.3-something` comes before `1.2.3`.
fn after(a: &str, b: &str) -> bool {
    let read = |v: &str| (v.split('-').next().unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>(), v.contains('-'));
    let ((a, early), (b, was_early)) = (read(a), read(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).unwrap_or(&0), b.get(i).unwrap_or(&0));
        if x != y { return x > y }
    }
    was_early && !early
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_follow_each_other() {
        for (a, b, yes) in [("1.2.0", "1.1.9", true), ("1.10", "1.9.5", true), ("1.2", "1.2.0", false), ("1.2.0", "1.2.0-beta", true), ("1.2.0-beta", "1.2.0", false), ("1.1", "1.2", false)] {
            assert_eq!(after(a, b), yes, "{a} after {b}");
        }
    }
    #[test]
    fn only_a_finished_installer_counts() {
        let r = |state: &str| serde_json::json!({"tag_name": "v9.0.0", "body": "New", "assets": [{"name": "app.apk", "state": "uploaded", "browser_download_url": "a"}, {"name": "BitChord-9.0.0-Windows-x64-Setup.exe", "state": state, "browser_download_url": "b"}]});
        let ends = ["-windows-x64-setup.exe"];
        assert_eq!(newer(&r("uploaded"), "1.0", &ends), Some(Update { version: "9.0.0".into(), url: "b".into(), notes: Some("New".into()) }));
        assert_eq!(newer(&r("starter"), "1.0", &ends), None);
        assert_eq!(newer(&r("uploaded"), "9.0.0", &ends), None);
    }
}

//! What a file of music says about itself.
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataContainer, MetadataOptions, StandardTag, StandardVisualKey, Tag};
use std::path::Path;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub track: Option<u32>,
    pub seconds: Option<u32>,
    pub cover: Option<Vec<u8>>,
    /// Lyrics kept in the file, and the name they are kept under.
    pub lyrics: Vec<(String, String)>,
}
pub fn read(path: &Path) -> Option<Tags> {
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) { hint.with_extension(e); }
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).ok()?), MediaSourceStreamOptions::default());
    let mut from = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let mut out = Tags::default();
    let info = from.media_info();
    let whole = info.time_base.and_then(|b| b.calc_duration(info.duration?)).map(|t| t.as_secs_f64());
    out.seconds = from.default_track(TrackType::Audio).and_then(|t| t.time_base?.calc_duration(t.duration?)).map(|t| t.as_secs_f64()).or(whole).map(|s| s as u32).filter(|s| *s > 0);
    let mut by = None;
    let mut meta = from.metadata();
    if let Some(m) = meta.skip_to_latest() {
        for c in std::iter::once(&m.media).chain(m.per_track.iter().map(|p| &p.metadata)) { take(c, &mut out, &mut by) }
    }
    out.artist = out.artist.or(by);
    Some(out)
}
/// The words kept in a song's file, or beside it: timed word by word if there are such.
pub fn lyrics(path: &Path) -> Option<String> {
    const MOST: u64 = 8 << 20;
    let kind = path.extension()?.to_str()?.to_lowercase();
    if kind == "m3u8" {
        let beside = path.with_file_name("lyrics.lrc");
        if !(1..=MOST).contains(&beside.metadata().ok()?.len()) { return None }
        return std::fs::read_to_string(beside).ok().filter(|t| !t.trim().is_empty());
    }
    let all = read(path)?.lyrics;
    let named = |name: &str| all.iter().find(|(k, v)| k.to_uppercase().ends_with(name) && !v.trim().is_empty()).map(|l| l.1.clone());
    named("BITCHORD_LYRICS").or_else(|| named("LYRICS")).or_else(|| named("LYR"))
}
fn take(c: &MetadataContainer, out: &mut Tags, by: &mut Option<String>) {
    let put = |to: &mut Option<String>, s: &str| if to.is_none() && !s.trim().is_empty() { *to = Some(s.trim().into()) };
    for Tag { raw, std } in &c.tags {
        match std {
            Some(StandardTag::TrackTitle(s)) => put(&mut out.title, s),
            Some(StandardTag::Artist(s)) => put(&mut out.artist, s),
            Some(StandardTag::AlbumArtist(s)) => put(by, s),
            Some(StandardTag::Album(s)) => put(&mut out.album, s),
            Some(StandardTag::TrackNumber(n)) => { out.track.get_or_insert(*n as u32); }
            _ => {}
        }
        let k = raw.key.to_lowercase();
        if k.contains("lyr") || k.contains("lyrics") { out.lyrics.push((raw.key.clone(), raw.value.to_string())) }
    }
    let v = c.visuals.iter().find(|v| v.usage == Some(StandardVisualKey::FrontCover)).or(c.visuals.first());
    if let (None, Some(v)) = (&out.cover, v) { if !v.data.is_empty() { out.cover = Some(v.data.to_vec()) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A frame of an ID3 tag.
    fn frame(id: &str, body: &[u8]) -> Vec<u8> { [id.as_bytes(), &(body.len() as u32).to_be_bytes(), &[0, 0], body].concat() }
    #[test]
    fn an_mp3_says_what_it_is() {
        let text = |s: &str| [&[3], s.as_bytes()].concat();
        let frames = [frame("TIT2", &text("Ängel")), frame("TPE1", &text("Élan")), frame("TALB", &text("Night")), frame("TRCK", &text("3/9")), frame("APIC", b"\0image/png\0\x03\0PIC")].concat();
        let n = frames.len() as u32;
        let size = [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127];
        // Silence: frames of 417 bytes at 128 kbps and 44.1 kHz.
        let sound: Vec<u8> = (0..120).flat_map(|_| { let mut f = vec![0u8; 417]; f[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]); f }).collect();
        let file = std::env::temp_dir().join(format!("bitchord-tags-{}.mp3", std::process::id()));
        std::fs::write(&file, [b"ID3\x03\0\0".as_slice(), &size, &frames, &sound].concat()).unwrap();
        let t = read(&file);
        std::fs::remove_file(&file).unwrap();
        let t = t.unwrap();
        assert_eq!((t.title.as_deref(), t.artist.as_deref(), t.album.as_deref(), t.track), (Some("Ängel"), Some("Élan"), Some("Night"), Some(3)));
        assert_eq!((t.cover.as_deref(), t.seconds), (Some(b"PIC".as_slice()), Some(3)));
    }
    #[test]
    #[ignore = "needs ffmpeg"]
    fn words_are_read_from_files() {
        let dir = std::env::temp_dir().join(format!("bitchord-words-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, extra) in [("a.flac", vec![]), ("a.m4a", vec!["-c:a", "aac"]), ("a.webm", vec!["-c:a", "libopus"])] {
            let file = dir.join(name);
            let ok = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=1", "-metadata", "LYRICS=[00:01.00]one"]).args(extra).arg(&file).status().unwrap();
            assert!(ok.success());
            assert_eq!(lyrics(&file).as_deref(), Some("[00:01.00]one"), "{name}: {:?}", read(&file).map(|t| t.lyrics));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

//! What two devices say to each other. The names are the phone's, field for field.
use serde::{Deserialize, Serialize};

pub const VERSION: i32 = 1;
pub const PORT: u16 = 47231;
/// How much of a queue is sent: this many behind what plays, and ahead of it.
pub const BEHIND: usize = 20;
pub const AHEAD: usize = 150;

fn no(b: &bool) -> bool { !b }
fn one() -> f32 { 1.0 }

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub v: i32,
    pub id: String,
    pub name: String,
    pub platform: String,
    pub form: String,
    #[serde(default)]
    pub app: String,
    pub nonce: String,
    /// Whether the one that listens has a key for the one that called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<bool>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(skip_serializing_if = "no")]
    pub explicit: bool,
    #[serde(skip_serializing_if = "no")]
    pub video: bool,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub active: bool,
    pub playing: bool,
    #[serde(default)]
    pub buffering: bool,
    #[serde(default)]
    pub ended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    /// When it was sent.
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub repeat: String,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default = "one")]
    pub rate: f32,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    pub tracks: Vec<Track>,
    pub index: i32,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub repeat: String,
    #[serde(default)]
    pub shuffle: bool,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Control {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shuffle: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autoplay: Option<bool>,
}
impl Control { pub fn new(action: &str) -> Control { Control { action: action.into(), ..Control::default() } } }
/// Another source of music, by its address. A module only runs on the phone.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Addon { pub url: String, pub name: String, #[serde(default)] pub kind: String }

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Said {
    Hello(Hello),
    Pair { r#pub: String },
    Ready { #[serde(default, skip_serializing_if = "Option::is_none")] name: Option<String> },
    Error { code: String, #[serde(default, skip_serializing_if = "Option::is_none")] message: Option<String> },
    Ping { at: i64 },
    Pong { at: i64 },
    State(State),
    Queue { tracks: Vec<Track>, index: i32 },
    /// "Play this there."
    Load(Load),
    Control(Control),
    /// The one who says it has taken the music back.
    Release { #[serde(default)] stop: bool },
    Device { name: String },
    AddonsRequest,
    Addons { addons: Vec<Addon> },
    Favorite { id: String, liked: bool },
    /// Something a newer one says.
    #[serde(other)]
    Other,
}
impl Said {
    pub fn text(&self) -> String { serde_json::to_string(self).unwrap_or_default() }
    pub fn read(text: &[u8]) -> Option<Said> { serde_json::from_slice(text).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_is_written_as_the_phone_reads_it() {
        assert_eq!(Said::AddonsRequest.text(), r#"{"t":"addonsRequest"}"#);
        assert_eq!(Said::Control(Control { position_ms: Some(1500), ..Control::new("seek") }).text(), r#"{"t":"control","action":"seek","positionMs":1500}"#);
        assert_eq!(Said::Pair { r#pub: "BA==".into() }.text(), r#"{"t":"pair","pub":"BA=="}"#);
        let t = Track { id: "dQw4w9WgXcQ".into(), title: "A".into(), artist: "B".into(), duration_ms: Some(1000), ..Track::default() };
        assert_eq!(Said::Queue { tracks: vec![t], index: 0 }.text(), r#"{"t":"queue","tracks":[{"id":"dQw4w9WgXcQ","title":"A","artist":"B","durationMs":1000}],"index":0}"#);
    }
    #[test]
    fn what_the_phone_writes_is_read() {
        let Some(Said::State(s)) = Said::read(br#"{"t":"state","active":true,"playing":true,"buffering":false,"ended":false,"track":{"id":"dQw4w9WgXcQ","title":"A","artist":"B","explicit":false,"video":true},"positionMs":42,"durationMs":100,"volume":0.5,"repeat":"all","shuffle":true,"rate":1.0,"more":3}"#) else { panic!() };
        assert!(s.active && s.track.unwrap().video && s.position_ms == 42 && s.repeat == "all" && s.shuffle);
        assert!(matches!(Said::read(br#"{"t":"hello","v":1,"id":"p","name":"Phone","platform":"android","form":"phone","app":"1.11","nonce":"AA==","known":false}"#), Some(Said::Hello(h)) if h.known == Some(false)));
        assert_eq!(Said::read(br#"{"t":"lyrics","id":"x","found":false}"#), Some(Said::Other));
        assert_eq!(Said::read(br#"{"t":"addonsRequest"}"#), Some(Said::AddonsRequest));
        assert!(Said::read(b"no").is_none());
    }
}

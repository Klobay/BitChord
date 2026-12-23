//! Music kept on this computer.
use crate::state::State;
use bcore::model::Song;

/// The picture inside a file of music.
pub fn cover(_path: &str) -> Option<Vec<u8>> { None }
impl State {
    pub fn load_local(&mut self, _id: &str) {}
    pub fn add_to_local(&mut self, _id: &str, _songs: &[Song]) {}
}

//! The server that gives artists' names as they sign them.
use crate::http;

pub fn usable(base: &str) -> bool { base.starts_with("http://") || base.starts_with("https://") }
/// Whether there is such a server at the address.
pub fn answers(base: &str) -> bool { usable(base) && http::get(&format!("{base}/v1/health")).timeout(15).send().is_ok_and(|r| (200..300).contains(&r.status)) }

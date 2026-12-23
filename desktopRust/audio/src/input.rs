//! Where the bytes of a song come from: a file, or an address read a piece at a time.
use bcore::{http, log};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use symphonia::core::io::MediaSource;

pub type Headers = Vec<(String, String)>;

/// A song on the network. It is asked for in windows, because YouTube slows down anyone who asks for all of it at once.
pub struct Web {
    url: String,
    headers: Headers,
    window: Option<u64>,
    len: Option<u64>,
    at: u64,
    body: Option<(Box<dyn Read + Send + Sync>, u64)>,
    closed: Arc<AtomicBool>,
}
fn other(e: impl ToString) -> io::Error { io::Error::new(io::ErrorKind::Other, e.to_string()) }
/// Said of an address that no longer works, so that a new one is worth asking for.
pub const REFUSED: &str = "The address was refused";
impl Web {
    pub fn open(url: &str, headers: &Headers, window: Option<u64>, closed: Arc<AtomicBool>) -> io::Result<Web> {
        let mut w = Web { url: url.into(), headers: headers.clone(), window, len: None, at: 0, body: None, closed };
        w.ask()?;
        Ok(w)
    }
    fn ask(&mut self) -> io::Result<()> {
        let end = self.window.map(|n| (self.at / n + 1) * n - 1).map(|e| self.len.map_or(e, |l| e.min(l - 1)));
        let mut r = http::get(&self.url).timeout(20).header("Range", format!("bytes={}-{}", self.at, end.map_or(String::new(), |e| e.to_string())));
        for (k, v) in &self.headers { r = r.header(k, v) }
        let o = r.open().map_err(other)?;
        match o.status {
            206 => {
                self.len = o.total().or(self.len);
                self.body = Some((o.body, end.map(|e| e + 1).or(self.len).unwrap_or(u64::MAX)));
            }
            200 => {
                self.len = o.total().or(self.len);
                self.window = None;
                let mut body = o.body;
                if self.at > 0 { io::copy(&mut (&mut body).take(self.at), &mut io::sink())?; }
                self.body = Some((body, self.len.unwrap_or(u64::MAX)));
            }
            403 | 404 | 410 => return Err(other(REFUSED)),
            s => return Err(other(format!("HTTP {s}"))),
        }
        Ok(())
    }
}
impl Read for Web {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut failed = 0;
        loop {
            if self.closed.load(Relaxed) { return Err(other("closed")) }
            if buf.is_empty() || self.len.is_some_and(|l| self.at >= l) { return Ok(0) }
            let got = match &mut self.body {
                Some((b, end)) if self.at < *end => { let n = buf.len().min((*end - self.at) as usize); b.read(&mut buf[..n]) }
                _ => { self.body = None; match self.ask() { Ok(()) => continue, Err(e) => Err(e) } }
            };
            match got {
                Ok(n) if n > 0 => { self.at += n as u64; return Ok(n) }
                // Cut short; ask again from here.
                Ok(_) if self.len.is_none() => return Ok(0),
                Ok(_) => self.body = None,
                Err(e) if e.to_string().contains(REFUSED) => return Err(e),
                Err(e) => { if failed >= 5 { return Err(e) } log!("reading again after: {e}"); self.body = None }
            }
            failed += 1;
            if failed > 6 { return Err(other("The connection keeps breaking")) }
            for _ in 0..failed * 5 { if self.closed.load(Relaxed) { break } std::thread::sleep(std::time::Duration::from_millis(100)) }
        }
    }
}
impl Seek for Web {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.at as i64 + d,
            SeekFrom::End(d) => self.len.ok_or_else(|| other("The length is not known"))? as i64 + d,
        };
        let to = u64::try_from(to).map_err(other)?;
        // A little further on is quicker read over than asked for.
        match &mut self.body {
            Some((b, end)) if to >= self.at && to < *end && to - self.at < 64 << 10 => {
                let skip = to - self.at;
                if io::copy(&mut b.take(skip), &mut io::sink())? < skip { self.body = None }
            }
            _ => self.body = None,
        }
        self.at = to;
        Ok(to)
    }
}
impl Web {
    pub fn size(&self) -> Option<u64> { self.len }
}
impl MediaSource for Web {
    fn is_seekable(&self) -> bool { self.len.is_some() }
    fn byte_len(&self) -> Option<u64> { self.len }
}

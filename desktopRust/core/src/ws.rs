//! Conversations that stay open.
use crate::{http, Res};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket};

pub struct Socket { s: WebSocket<MaybeTlsStream<TcpStream>> }
pub enum Got { Text(String), Nothing, Closed(String) }
impl Socket {
    pub fn open(url: &str, headers: &[(&str, &str)]) -> Res<Socket> {
        let mut r = url.into_client_request().map_err(|e| e.to_string())?;
        for (k, v) in headers {
            let k: tungstenite::http::HeaderName = k.parse().map_err(|_| "Bad header")?;
            r.headers_mut().insert(k, v.parse().map_err(|_| "Bad header")?);
        }
        let secure = url.starts_with("wss://");
        let host = http::host_of(url);
        let port = r.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
        let all: Vec<_> = (http::sent_to(&host).as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?.collect();
        let mut last = "Nowhere to connect to".to_string();
        let tcp = all.iter().find_map(|a| TcpStream::connect_timeout(a, Duration::from_secs(10)).map_err(|e| last = e.to_string()).ok()).ok_or(last)?;
        let _ = tcp.set_nodelay(true);
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(20)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(20)));
        let how = secure.then(|| tungstenite::Connector::Rustls(http::tls()));
        let (s, _) = tungstenite::client_tls_with_config(r, tcp, None, how).map_err(|e| e.to_string())?;
        Ok(Socket { s })
    }
    fn tcp(&self) -> Option<&TcpStream> { match self.s.get_ref() { MaybeTlsStream::Plain(t) => Some(t), MaybeTlsStream::Rustls(t) => Some(t.get_ref()), _ => None } }
    /// What comes within that time.
    pub fn read(&mut self, within: Duration) -> Got {
        if let Some(t) = self.tcp() { let _ = t.set_read_timeout(Some(within.max(Duration::from_millis(1)))); }
        match self.s.read() {
            Ok(Message::Text(t)) => Got::Text(t.to_string()),
            Ok(Message::Close(c)) => Got::Closed(c.map_or_else(String::new, |c| format!("{} {}", u16::from(c.code), c.reason))),
            Ok(_) => Got::Nothing,
            Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Got::Nothing,
            Err(e) => Got::Closed(e.to_string()),
        }
    }
    pub fn send(&mut self, text: &str) -> Res<()> { self.s.send(Message::text(text)).map_err(|e| e.to_string()) }
    pub fn close(mut self) { let _ = self.s.close(None); let _ = self.s.flush(); }
}

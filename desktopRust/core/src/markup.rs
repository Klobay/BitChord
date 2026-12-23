//! A small forgiving reader for the XML of timed lyrics and the HTML of lyric pages.

pub enum Node {
    Text(String),
    Tag(Tag),
}

#[derive(Default)]
pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

const VOID: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

impl Tag {
    pub fn attr(&self, name: &str) -> &str {
        self.attrs.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
    }
    /// An attribute with or without its namespace prefix.
    pub fn qualified(&self, name: &str) -> &str {
        let own = self.attr(name);
        if !own.is_empty() {
            return own;
        }
        let local = name.rsplit(':').next().unwrap_or(name);
        self.attrs.iter().find(|(k, _)| k.rsplit(':').next() == Some(local)).map_or("", |(_, v)| v)
    }
    pub fn tags(&self) -> impl Iterator<Item = &Tag> {
        self.kids.iter().filter_map(|n| match n {
            Node::Tag(t) => Some(t),
            Node::Text(_) => None,
        })
    }
    /// Every tag inside this one that passes, in document order.
    pub fn find<'a>(&'a self, pass: &dyn Fn(&Tag) -> bool) -> Vec<&'a Tag> {
        fn walk<'a>(t: &'a Tag, pass: &dyn Fn(&Tag) -> bool, out: &mut Vec<&'a Tag>) {
            for k in t.tags() {
                if pass(k) {
                    out.push(k);
                }
                walk(k, pass, out);
            }
        }
        let mut out = Vec::new();
        walk(self, pass, &mut out);
        out
    }
    pub fn text(&self) -> String {
        fn walk(t: &Tag, out: &mut String) {
            for k in &t.kids {
                match k {
                    Node::Text(s) => out.push_str(s),
                    Node::Tag(t) => walk(t, out),
                }
            }
        }
        let mut out = String::new();
        walk(self, &mut out);
        out
    }
}

pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|&(_, c)| c == ';').map(|(i, _)| i);
        let known = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "apos" => '\'',
                "quot" => '"',
                "nbsp" => ' ',
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let value = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => n.parse(),
                    };
                    char::from_u32(value.ok()?)?
                }
            };
            Some((c, end))
        });
        match known {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Reads a document into a nameless root. In HTML names are lowered and lone tags close themselves.
pub fn read(src: &str, html: bool) -> Tag {
    let mut open = vec![Tag::default()];
    let mut rest = src;
    let text = |open: &mut Vec<Tag>, s: String| {
        if !s.is_empty() {
            open.last_mut().unwrap().kids.push(Node::Text(s));
        }
    };
    fn close(open: &mut Vec<Tag>) {
        let done = open.pop().unwrap();
        open.last_mut().unwrap().kids.push(Node::Tag(done));
    }
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            text(&mut open, decode_entities(rest));
            break;
        };
        if at > 0 {
            text(&mut open, decode_entities(&rest[..at]));
            rest = &rest[at..];
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |i| &r[i + 3..]);
        } else if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>");
            text(&mut open, r[..end.unwrap_or(r.len())].into());
            rest = end.map_or("", |i| &r[i + 3..]);
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |i| &rest[i + 1..]);
        } else if let Some(r) = rest.strip_prefix("</") {
            let end = r.find('>').unwrap_or(r.len());
            let mut name = r[..end].trim().to_string();
            if html {
                name.make_ascii_lowercase();
            }
            if let Some(i) = open.iter().rposition(|t| t.name == name).filter(|&i| i > 0) {
                while open.len() > i {
                    close(&mut open);
                }
            }
            rest = r.get(end + 1..).unwrap_or("");
        } else if rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            let mut s = &rest[1..];
            let end = s.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(s.len());
            let mut tag = Tag { name: s[..end].into(), ..Tag::default() };
            if html {
                tag.name.make_ascii_lowercase();
            }
            s = &s[end..];
            let mut empty = false;
            loop {
                s = s.trim_start();
                if s.is_empty() {
                    break;
                }
                if let Some(r) = s.strip_prefix('>') {
                    s = r;
                    break;
                }
                if let Some(r) = s.strip_prefix('/') {
                    empty = r.starts_with('>');
                    s = r;
                    continue;
                }
                let end = s.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(s.len());
                if end == 0 {
                    s = &s[s.chars().next().unwrap().len_utf8()..];
                    continue;
                }
                let name = s[..end].to_string();
                s = s[end..].trim_start();
                let mut value = "";
                if let Some(r) = s.strip_prefix('=') {
                    let r = r.trim_start();
                    match r.chars().next() {
                        Some(q @ ('"' | '\'')) => {
                            let r = &r[1..];
                            let end = r.find(q).unwrap_or(r.len());
                            value = &r[..end];
                            s = r.get(end + 1..).unwrap_or("");
                        }
                        _ => {
                            let end = r.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(r.len());
                            value = &r[..end];
                            s = &r[end..];
                        }
                    }
                }
                tag.attrs.push((name, decode_entities(value)));
            }
            rest = s;
            let raw = html && (tag.name == "script" || tag.name == "style");
            let lone = empty || html && VOID.contains(&tag.name.as_str());
            let shut = format!("</{}", tag.name);
            open.push(tag);
            if lone {
                close(&mut open);
            } else if raw {
                rest = rest.find(&shut).map_or("", |i| &rest[i..]);
            }
        } else {
            text(&mut open, "<".into());
            rest = &rest[1..];
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    open.pop().unwrap()
}

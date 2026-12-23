//! Reading JSON that may lack anything.
use serde_json::Value;

pub trait J<'a>: Sized {
    fn v(self) -> Option<&'a Value>;
    fn o(self, key: &str) -> Option<&'a Value> {
        self.v()?.get(key).filter(|v| v.is_object())
    }
    fn a(self, key: &str) -> &'a [Value] {
        self.v().and_then(|v| v.get(key)).and_then(Value::as_array).map_or(&[], |a| a)
    }
    /// Anything that isn't an object or list, as text.
    fn s(self, key: &str) -> Option<String> {
        match self.v()?.get(key)? {
            Value::String(s) => Some(s.clone()),
            v @ (Value::Number(_) | Value::Bool(_)) => Some(v.to_string()),
            _ => None,
        }
    }
    fn n(self, key: &str) -> Option<f64> {
        match self.v()?.get(key)? { Value::Number(n) => n.as_f64(), Value::String(s) => s.trim().parse().ok(), _ => None }
    }
    fn b(self, key: &str) -> Option<bool> {
        match self.v()?.get(key)? { Value::Bool(b) => Some(*b), Value::String(s) => s.parse().ok(), _ => None }
    }
    /// Steps through objects: `p("a.b.c")`.
    fn p(self, path: &str) -> Option<&'a Value> {
        path.split('.').try_fold(self.v()?, |v, k| v.get(k)).filter(|v| v.is_object())
    }
    fn runs(self) -> String {
        self.a("runs").iter().filter_map(|r| r.get("text")?.as_str()).collect()
    }
}
impl<'a> J<'a> for &'a Value {
    fn v(self) -> Option<&'a Value> { Some(self) }
}
impl<'a> J<'a> for Option<&'a Value> {
    fn v(self) -> Option<&'a Value> { self }
}
pub fn filled(s: String) -> Option<String> {
    (!s.trim().is_empty()).then_some(s)
}
/// Every object called `name`, wherever it is, in the order they come.
pub fn every<'a>(root: Option<&'a Value>, name: &str) -> Vec<&'a Value> {
    fn walk<'a>(v: &'a Value, name: &str, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(m) => {
                if let Some(x) = m.get(name).filter(|x| x.is_object()) { out.push(x) }
                m.values().for_each(|x| walk(x, name, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, name, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    if let Some(r) = root { walk(r, name, &mut out) }
    out
}
pub fn find_str(v: Option<&Value>, key: &str) -> Option<String> {
    match v? {
        Value::Object(m) => v.s(key).or_else(|| m.values().find_map(|x| find_str(Some(x), key))),
        Value::Array(a) => a.iter().find_map(|x| find_str(Some(x), key)),
        _ => None,
    }
}
pub fn has_key(v: &Value, key: &str) -> bool {
    match v {
        Value::Object(m) => m.contains_key(key) || m.values().any(|x| has_key(x, key)),
        Value::Array(a) => a.iter().any(|x| has_key(x, key)),
        _ => false,
    }
}

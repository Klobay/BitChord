//! Compiles the analyser the phone app uses too, and makes the model that finds beats need less memory.
use std::collections::HashMap;
use std::path::Path;

fn main() {
    let (root, out) = ("../..", std::env::var("OUT_DIR").unwrap());
    let sources = ["audio_analysis", "tempo_analysis", "resampler", "mel_spectrogram"].map(|n| format!("{root}/native/analyzer/{n}.cpp"));
    // Microsoft's compiler lets nothing be caught unless told to.
    let mut c = cc::Build::new();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { c.flag("/EHsc"); }
    c.cpp(true).std("c++17").opt_level(2).warnings(false).include(format!("{root}/native")).files(&sources).file("src/native.cpp").compile("bitchord_measure");
    let model = format!("{root}/app/src/main/assets/beat_this_final0_q8.onnx");
    for f in sources.iter().map(String::as_str).chain(["src/native.cpp", "build.rs", &model]) { println!("cargo:rerun-if-changed={f}") }
    std::fs::write(Path::new(&out).join("beats.onnx"), cut(&std::fs::read(model).unwrap())).unwrap();
}

// ── The model ──
//
// Attention over 30 seconds makes a table of 1500 x 1500 for each head, and the model makes up to 32 of them at once: 290 MB.
// Here each step takes a few heads and a fifth of the rows, and waits for the one before it. The numbers that come out are the same.
const ROWS: i64 = 5;
const PART: i64 = 300;

fn number(b: &[u8], at: &mut usize) -> u64 { let (mut v, mut s) = (0, 0); loop { let x = b[*at]; *at += 1; v |= ((x & 127) as u64) << s; if x < 128 { return v } s += 7 } }
fn put(out: &mut Vec<u8>, mut v: u64) { while v > 127 { out.push(v as u8 | 128); v >>= 7 } out.push(v as u8) }
fn field(out: &mut Vec<u8>, n: u64, body: &[u8]) { put(out, n << 3 | 2); put(out, body.len() as u64); out.extend(body) }
fn int(out: &mut Vec<u8>, n: u64, v: u64) { put(out, n << 3); put(out, v) }
/// The parts of a message: which field, all its bytes, and the bytes inside.
fn parts(b: &[u8]) -> Vec<(u64, &[u8], &[u8])> {
    let (mut at, mut all) = (0, vec![]);
    while at < b.len() {
        let from = at;
        let tag = number(b, &mut at);
        let inside = match tag & 7 { 0 => { let s = at; number(b, &mut at); s..at } 1 => { at += 8; at - 8..at } 5 => { at += 4; at - 4..at } _ => { let n = number(b, &mut at) as usize; at += n; at - n..at } };
        all.push((tag >> 3, &b[from..at], &b[inside]));
    }
    all
}
struct Node<'a> { all: &'a [u8], ins: Vec<&'a str>, outs: Vec<&'a str>, name: &'a str, op: &'a str }
fn node(all: &[u8]) -> Node<'_> {
    let mut n = Node { all, ins: vec![], outs: vec![], name: "", op: "" };
    for (f, _, v) in parts(all) { let s = || std::str::from_utf8(v).unwrap(); match f { 1 => n.ins.push(s()), 2 => n.outs.push(s()), 3 => n.name = s(), 4 => n.op = s(), _ => {} } }
    n
}
fn op(kind: &str, ins: &[&str], out: &str, attribute: Option<(&str, i64)>) -> Vec<u8> {
    let mut n = vec![];
    for i in ins { field(&mut n, 1, i.as_bytes()) }
    field(&mut n, 2, out.as_bytes());
    field(&mut n, 3, format!("{out}/{kind}").as_bytes());
    field(&mut n, 4, kind.as_bytes());
    if let Some((name, v)) = attribute {
        let mut a = vec![];
        field(&mut a, 1, name.as_bytes());
        int(&mut a, 3, v as u64);
        int(&mut a, 20, 2);
        field(&mut n, 5, &a);
    }
    n
}
fn cut(model: &[u8]) -> Vec<u8> {
    let top = parts(model);
    let graph = parts(top.iter().find(|p| p.0 == 7).expect("no graph").2);
    let nodes: Vec<Node> = graph.iter().filter(|p| p.0 == 1).map(|p| node(p.2)).collect();
    let made: HashMap<&str, usize> = nodes.iter().enumerate().flat_map(|(i, n)| n.outs.iter().map(move |o| (*o, i))).collect();
    let (mut gone, mut new, mut constants): (Vec<usize>, HashMap<usize, Vec<Vec<u8>>>, Vec<Vec<u8>>) = Default::default();
    let mut constant = |name: &str, dims: &[u64], kind: u64, raw: &[u8]| { let mut t = vec![]; for d in dims { int(&mut t, 1, *d) } int(&mut t, 2, kind); field(&mut t, 8, name.as_bytes()); field(&mut t, 9, raw); constants.push(t) };
    constant("cut/zero", &[], 1, &0f32.to_le_bytes());
    let mut pair = |name: &str, a: i64, b: i64| constant(name, &[2], 7, &[a.to_le_bytes(), b.to_le_bytes()].concat());
    pair("cut/axes0", 0, 2);
    pair("cut/axes1", 1, 2);
    for (i, n) in nodes.iter().enumerate().filter(|(_, n)| n.op == "Softmax" && !n.name.contains("attnF")) {
        let (first, last) = (made[n.ins[0]], nodes.iter().position(|m| m.op == "MatMul" && m.ins[0] == n.outs[0]).expect("not attention"));
        // How many tables there are, and how many go at once.
        let (axis, total, step) = match n.name { s if s.contains("blocks.0/") && s.contains("attnT") => (0, 32, 2), s if s.contains("blocks.1/") && s.contains("attnT") => (0, 16, 1), s if s.contains("attnT") => (0, 8, 1), _ => (1, 16, 2) };
        let t = n.name;
        let (mut list, mut done, mut before) = (vec![], vec![], String::new());
        for h in 0..total / step {
            let mut rows = vec![];
            for r in 0..ROWS {
                let p = format!("{h}.{r}");
                pair(&format!("{t}/from{p}"), h * step, r * PART);
                pair(&format!("{t}/to{p}"), h * step + step, if r + 1 == ROWS { i64::MAX } else { (r + 1) * PART });
                let mut from = format!("{t}/from{p}");
                if !before.is_empty() {
                    // Adds nothing, but can't be done before the previous part is.
                    for (kind, ins, out, a) in [("ReduceSum", vec![before.clone()], "all", Some(("keepdims", 0))), ("Mul", vec![format!("{t}/all{p}"), "cut/zero".into()], "none", None), ("Cast", vec![format!("{t}/none{p}")], "wait", Some(("to", 7))), ("Add", vec![from.clone(), format!("{t}/wait{p}")], "start", None)] {
                        list.push(op(kind, &ins.iter().map(String::as_str).collect::<Vec<_>>(), &format!("{t}/{out}{p}"), a));
                    }
                    from = format!("{t}/start{p}");
                }
                // The first of a pair is which heads, the second which rows; keys and values are needed whole.
                list.push(op("Slice", &[nodes[first].ins[0], &from, &format!("{t}/to{p}"), &format!("cut/axes{axis}")], &format!("{t}/q{p}"), None));
                if r == 0 {
                    pair(&format!("{t}/end{h}"), h * step + step, i64::MAX);
                    for (x, s) in [(nodes[first].ins[1], "k"), (nodes[last].ins[1], "v")] { list.push(op("Slice", &[x, &from, &format!("{t}/end{h}"), &format!("cut/axes{axis}")], &format!("{t}/{s}{h}"), None)) }
                }
                list.push(op("MatMul", &[&format!("{t}/q{p}"), &format!("{t}/k{h}")], &format!("{t}/table{p}"), None));
                list.push(op("Softmax", &[&format!("{t}/table{p}")], &format!("{t}/share{p}"), Some(("axis", -1))));
                before = format!("{t}/out{p}");
                list.push(op("MatMul", &[&format!("{t}/share{p}"), &format!("{t}/v{h}")], &before, None));
                rows.push(before.clone());
            }
            done.push(format!("{t}/head{h}"));
            list.push(op("Concat", &rows.iter().map(String::as_str).collect::<Vec<_>>(), &done[h as usize], Some(("axis", 2))));
        }
        list.push(op("Concat", &done.iter().map(String::as_str).collect::<Vec<_>>(), nodes[last].outs[0], Some(("axis", axis))));
        gone.extend([first, i, last]);
        new.insert(last, list);
    }
    assert_eq!(new.len(), 9, "the model is another one");
    let mut g = vec![];
    for (i, n) in nodes.iter().enumerate() {
        if let Some(list) = new.get(&i) { list.iter().for_each(|n| field(&mut g, 1, n)) } else if !gone.contains(&i) { field(&mut g, 1, n.all) }
    }
    for c in &constants { field(&mut g, 5, c) }
    for p in graph.iter().filter(|p| p.0 != 1) { g.extend(p.1) }
    let mut out = vec![];
    for p in &top { if p.0 == 7 { field(&mut out, 7, &g) } else { out.extend(p.1) } }
    out
}

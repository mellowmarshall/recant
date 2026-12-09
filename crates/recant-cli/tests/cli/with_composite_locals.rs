use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
struct Point { x: u32, y: u32 }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { w: u64, ok: bool }
struct Point { x: u32, y: u32, mode: Mode, inner: Inner, row: [u32; 2] }
struct Twin { x: u32, y: u32, mode: Mode, inner: Inner, row: [u32; 2] }
struct Cell { x: u32, y: u32 }
const M: (Mode, u8) = (Mode::B, 1)
const C: Cell = Cell { x: 1, y: 2 }
x: u32
i: u32
mv: Mode
tv: Tagged
pt: Point
pair: (u32, bool)
arr: [u32; 2]
cells: [Cell; 2]
lmv: lib::Mode
lpt: lib::Point
big: u64
";

const SECRETS: &str = "smv: secret Mode
spt: secret Point
cell: Cell
sout: secret u32
";

const RUNTIME: &str = "fn take(e: &Mode, p: &Point, out: &mut u32) {
  with { let f: Mode = e; let q: Point = p } do {
    if f == Mode::B { out += 1 << 20 }
    out += q.y << 24
  }
}
fn main() {
  with { let e: Mode = mv } do { if e == Mode::B { x += 1 } }
  with { let t: Tagged = tv } do { if let Tagged::On(v) = t { x += v << 1 } }
  with { let p: Point = pt } do {
    x += p.x << 4
    if p.mode == Mode::B { x += 1 << 8 }
    if p.inner.ok { x += 1 << 9 }
    x += p.row[1] << 10
    big += p.inner.w
    with { let n: Inner = p.inner; let d: Mode = p.mode } do {
      if n.ok { x += 1 << 13 }
      if d == Mode::B { x += 1 << 14 }
    }
  }
  with { let c: (u32, bool) = pair } do { if c.1 { x += c.0 << 15 } }
  with { let r: [u32; 2] = arr } do { x += r[1] << 16 }
  with { let q: Cell = cells[i] } do { x += q.y << 17 }
  with { let e: lib::Mode = lmv } do { if e == lib::Mode::B { x += 1 << 18 } }
  with { let p: lib::Point = lpt } do { x += p.x << 19 }
  cant take(&mv, &pt, &mut x)
}
// run: {} -> {} with fuel 65536 with budget 65536
// run: { i = 1, mv.tag = 1, tv.tag = 1, tv.p0 = 3, pt.x = 5, pt.y = 2, pt.mode.tag = 1, pt.inner.w = 4294967298, pt.inner.ok = 1, pt.row[0] = 7, pt.row[1] = 1, pair.0 = 1, pair.1 = 1, arr[0] = 9, arr[1] = 1, cells[1].y = 1, lmv.tag = 1, lpt.x = 1 } -> { x = 35645271, i = 1, mv.tag = 1, tv.tag = 1, tv.p0 = 3, pt.x = 5, pt.y = 2, pt.mode.tag = 1, pt.inner.w = 4294967298, pt.inner.ok = 1, pt.row[0] = 7, pt.row[1] = 1, pair.0 = 1, pair.1 = 1, arr[0] = 9, arr[1] = 1, cells[1].y = 1, lmv.tag = 1, lpt.x = 1, big = 4294967298 } with fuel 65536 with budget 65536
// run: { i = 2 } -> stop SAssert with fuel 65536 with budget 65536
";

const KEPT: &str = "fn main() {
  with { let e: Mode = M.0 } do { if e == Mode::B { x += 1 } }
  with { let e: secret Mode = M.0 } do { sout ^= e.tag << 1 }
  with { let c: Cell = C } do { x += c.y << 2 }
  with { let c: Cell = Cell { x: 1, y: 2 } } do { x += c.x << 4 }
  with { let e: secret Mode = smv; let q: secret Point = spt } do {
    sout += q.x + q.row[1]
    sout ^= e.tag << 8
  }
  with { let e: secret Mode = mv } do { sout ^= e.tag << 9 }
  local p: Point = pt { x += p.y << 5 } delocal p = pt
  local e: Mode = mv { if e == Mode::B { x += 1 << 7 } } delocal e = mv
}
// run: {} -> { x = 25, sout = 2 } with fuel 65536 with budget 65536
// run: { mv.tag = 1, pt.y = 1, smv.tag = 1, spt.x = 3, spt.row[1] = 4 } -> { x = 185, mv.tag = 1, pt.y = 1, smv.tag = 1, spt.x = 3, spt.row[1] = 4, sout = 777 } with fuel 65536 with budget 65536
";

const ELEMENTS: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct Cfg { mode: Mode, t: Tagged }
x: u32
i: u32
modes: [Mode; 2]
tags: [Tagged; 2]
cfgs: [Cfg; 2]
fn main() {
  with { let e: Mode = modes[i] } do { if e == Mode::B { x += 1 } }
  with { let t: Tagged = tags[i] } do { if let Tagged::On(v) = t { x += v << 1 } }
  with { let c: Cfg = cfgs[i]; let u: Tagged = c.t } do {
    if c.mode == Mode::B { x += 1 << 8 }
    if let Tagged::On(v) = u { x += v << 9 }
  }
}
// run: {} -> {} with fuel 65536 with budget 65536
// run: { i = 1, modes[1].tag = 1, tags[1].tag = 1, tags[1].p0 = 5, cfgs[1].mode.tag = 1, cfgs[1].t.tag = 1, cfgs[1].t.p0 = 3 } -> { x = 1803, i = 1, modes[1].tag = 1, tags[1].tag = 1, tags[1].p0 = 5, cfgs[1].mode.tag = 1, cfgs[1].t.tag = 1, cfgs[1].t.p0 = 3 } with fuel 65536 with budget 65536
// run: { i = 2 } -> stop SAssert with fuel 65536 with budget 65536
";

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rc"), LIB).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn passes(path: &str) {
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both"],
        vec!["test", path, "--engine", "both", "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

fn rejects(dir: &Dir, tag: &str, body: &str, messages: &[&str]) -> String {
    let source = format!("{HEAD}{SECRETS}fn main() {{\n  {body}\n}}\n");
    let result = recant(&["check", &dir.write(&format!("{tag}.rc"), &source)]);
    assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
    let seen = format!("{}{}", result.out, result.err);
    for message in messages {
        assert!(seen.contains(message), "{body}: {seen}");
    }
    assert!(!seen.contains("$local"), "{body}: {seen}");
    assert!(!seen.contains("__"), "{body}: {seen}");
    seen
}

#[test]
fn with_composite_locals_copy_runtime_places_on_mir_and_emulator() {
    let dir = Dir::new("with-composite-locals-runtime");
    passes(&dir.write("main.rc", &format!("{HEAD}{RUNTIME}")));
}

#[test]
fn with_composite_locals_copy_enum_and_record_array_elements() {
    let dir = Dir::new("with-composite-locals-elements");
    passes(&dir.write("main.rc", ELEMENTS));
}

#[test]
fn with_composite_locals_keep_constants_and_secret_copies() {
    let dir = Dir::new("with-composite-locals-kept");
    passes(&dir.write("main.rc", &format!("{HEAD}{SECRETS}{KEPT}")));
}

#[test]
fn with_composite_locals_refuse_duplicate_and_shadowed_names() {
    let dir = Dir::new("with-composite-locals-shadow");
    for (tag, body) in [
        ("enum", "with { let e = M.0; let e = M.0 } do { x += 1 }"),
        (
            "typed-enum",
            "with { let e: Mode = mv; let e: Mode = mv } do { x += 1 }",
        ),
        (
            "record",
            "with { let c: Cell = C; let c: Cell = C } do { x += 1 }",
        ),
        (
            "array",
            "with { let r: [u32; 2] = arr; let r: [u32; 2] = arr } do { x += 1 }",
        ),
        (
            "scalar-record",
            "with { let a = 1; let a: Cell = C } do { x += 1 }",
        ),
        (
            "record-scalar",
            "with { let a: Cell = C; let a = 1 } do { x += 1 }",
        ),
        (
            "scalar-enum",
            "with { let a = 1; let a = M.0 } do { x += 1 }",
        ),
        (
            "enum-scalar",
            "with { let a = M.0; let a = 1 } do { x += 1 }",
        ),
        (
            "array-record",
            "with { let r: [u32; 2] = arr; let r: Cell = C } do { x += 1 }",
        ),
        (
            "record-array",
            "with { let r: Cell = C; let r: [u32; 2] = arr } do { x += 1 }",
        ),
        (
            "outer-scalar",
            "with { let a = 1 } do { with { let a: Cell = C } do { x += 1 } }",
        ),
        (
            "outer-record",
            "with { let a: Cell = C } do { with { let a: Cell = C } do { x += 1 } }",
        ),
        (
            "outer-record-enum",
            "with { let a: Cell = C } do { with { let a = M.0 } do { x += 1 } }",
        ),
        (
            "outer-enum-array",
            "with { let a = M.0 } do { with { let a: [u32; 2] = arr } do { x += 1 } }",
        ),
        (
            "local-record",
            "local a: Cell = C { local a: Cell = C { x += 1 } delocal a = C } delocal a = C",
        ),
        (
            "local-scalar-record",
            "local a = 1 { local a: Cell = C { x += 1 } delocal a = C } delocal a = 1",
        ),
        (
            "local-array-scalar",
            "local a: [u32; 2] = arr { local a = 1 { x += 1 } delocal a = 1 } delocal a = arr",
        ),
        (
            "local-with",
            "local a: Cell = C { with { let a: Mode = mv } do { x += 1 } } delocal a = C",
        ),
    ] {
        rejects(&dir, tag, body, &["R-WF-007"]);
    }
}

#[test]
fn with_composite_locals_require_the_exact_nominal_type() {
    let dir = Dir::new("with-composite-locals-nominal");
    for (tag, body) in [
        ("other", "with { let e: Other = mv } do { x += 1 }"),
        ("imported", "with { let e: Mode = lmv } do { x += 1 }"),
        ("local", "with { let e: lib::Mode = mv } do { x += 1 }"),
        ("twin", "with { let p: Twin = pt } do { x += 1 }"),
        (
            "imported-record",
            "with { let p: lib::Point = cell } do { x += 1 }",
        ),
        ("literal", "with { let e: Mode = 1 } do { x += 1 }"),
        ("word", "with { let e: Mode = x } do { x += 1 }"),
        ("tagged", "with { let e: Mode = tv } do { x += 1 }"),
        ("unit", "with { let e: Tagged = mv } do { x += 1 }"),
        ("field", "with { let e: Other = pt.mode } do { x += 1 }"),
        ("element", "with { let p: Point = cells[i] } do { x += 1 }"),
        ("tuple", "with { let c: (u32, u32) = pair } do { x += 1 }"),
        ("length", "with { let r: [u32; 3] = arr } do { x += 1 }"),
        ("local", "local e: Other = mv { x += 1 } delocal e = mv"),
    ] {
        rejects(&dir, tag, body, &["R-WF-027"]);
    }
    for (tag, body) in [
        ("record", "with { let p: Point = p } do { x += 1 }"),
        ("enum", "with { let e: Mode = e } do { x += 1 }"),
    ] {
        rejects(&dir, &format!("self-{tag}"), body, &["R-WF-004"]);
    }
}

#[test]
fn with_composite_locals_keep_secrets_out_of_public_locals() {
    let dir = Dir::new("with-composite-locals-secret");
    for (tag, body, code, names) in [
        (
            "enum",
            "with { let e: Mode = smv } do { x += 1 }",
            "R-SEC-004",
            &["public `e` from secret `smv.tag`"][..],
        ),
        (
            "untyped-enum",
            "with { let e = smv } do { x += 1 }",
            "R-SEC-004",
            &["public `e` from secret `smv`"],
        ),
        (
            "record",
            "with { let p: Point = spt } do { x += 1 }",
            "R-SEC-004",
            &[
                "public `p.x` from secret `spt.x`",
                "public `p.mode.tag` from secret `spt.mode.tag`",
                "public `p.inner.w` from secret `spt.inner.w`",
            ],
        ),
        (
            "outer-record",
            "with { let c: secret Cell = cell } do { with { let d: Cell = c } do { x += 1 } }",
            "R-SEC-004",
            &["public `d.x` from secret `c.x`"],
        ),
        (
            "outer-enum",
            "with { let e: secret Mode = mv } do { with { let d: Mode = e } do { x += 1 } }",
            "R-SEC-004",
            &["public `d` from secret `e`"],
        ),
        (
            "outer-array",
            "with { let s: secret [u32; 2] = arr } do { with { let r: [u32; 2] = s } do { x += 1 } }",
            "R-SEC-004",
            &["public `r` from secret `s`"],
        ),
        (
            "branch",
            "with { let e: secret Mode = smv } do { if e == Mode::B { x += 1 } }",
            "R-SEC-001",
            &["reads secret `e`"],
        ),
        (
            "public-source-branch",
            "with { let e: secret Mode = mv } do { if e == Mode::B { x += 1 } }",
            "R-SEC-001",
            &["reads secret `e`"],
        ),
        (
            "field-branch",
            "with { let p: secret Point = spt } do { if p.mode == Mode::B { x += 1 } }",
            "R-SEC-001",
            &["reads secret `p.mode`"],
        ),
        (
            "leak",
            "with { let p: secret Point = spt } do { x += p.x }",
            "R-SEC-004",
            &["public `x` from secret `p.x`"],
        ),
        (
            "public-source-leak",
            "with { let p: secret Point = pt } do { x += p.row[1] }",
            "R-SEC-004",
            &["public `x`"],
        ),
    ] {
        let mut messages = vec![code];
        messages.extend(names);
        rejects(&dir, tag, body, &messages);
    }
}

#[test]
fn with_composite_locals_keep_uncomputation_exact() {
    let dir = Dir::new("with-composite-locals-uncompute");
    for (tag, body, name) in [
        (
            "enum-source",
            "with { let e: Mode = mv } do { mv.tag += 1 }",
            "writes `mv.tag`, which its setup reads",
        ),
        (
            "enum-local",
            "with { let e: Mode = mv } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "tagged-source",
            "with { let t: Tagged = tv } do { tv.tag += 1 }",
            "writes `tv.tag`, which its setup reads",
        ),
        (
            "record-source",
            "with { let p: Point = pt } do { pt.x += 1 }",
            "writes `pt.x`, which its setup reads",
        ),
        (
            "record-local",
            "with { let p: Point = pt } do { p.x += 1 }",
            "writes local `p.x`, which its setup writes",
        ),
        (
            "array-field-source",
            "with { let p: Point = pt } do { pt.row[0] += 1 }",
            "writes `pt.row`, which its setup reads",
        ),
        (
            "array-field-local",
            "with { let p: Point = pt } do { p.row[0] += 1 }",
            "writes local `p.row`, which its setup writes",
        ),
        (
            "tuple-source",
            "with { let c: (u32, bool) = pair } do { pair.0 += 1 }",
            "writes `pair.0`, which its setup reads",
        ),
        (
            "array-source",
            "with { let r: [u32; 2] = arr } do { arr[1] += 1 }",
            "writes `arr`, which its setup reads",
        ),
        (
            "array-local",
            "with { let r: [u32; 2] = arr } do { r[0] += 1 }",
            "writes local `r`, which its setup writes",
        ),
        (
            "element-source",
            "with { let q: Cell = cells[i] } do { cells[i].x += 1 }",
            "writes `cells.x`, which its setup reads",
        ),
        (
            "element-index",
            "with { let q: Cell = cells[i] } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "imported-source",
            "with { let p: lib::Point = lpt } do { lpt.x += 1 }",
            "writes `lpt.x`, which its setup reads",
        ),
    ] {
        rejects(&dir, tag, body, &["R-WF-028", name]);
    }
}

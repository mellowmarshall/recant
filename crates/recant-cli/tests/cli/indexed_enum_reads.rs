use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
struct Inner { w: u64, ok: bool, mode: Mode }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { w: u64, s: i64, ok: bool, mode: Mode }
struct Twin { w: u64, s: i64, ok: bool, mode: Mode }
struct Cfg { mode: Mode, tagged: Tagged, inner: Inner, n: u32 }
struct LCfg { mode: lib::Mode, inner: lib::Inner }
x: u32
i: u32
big: u64
neg: i64
modes: [Mode; 4]
tagged: [Tagged; 4]
cfgs: [Cfg; 4]
lib_modes: [lib::Mode; 4]
lib_cfgs: [LCfg; 4]
";

const SECRETS: &str = "si: secret u32
sout: secret u32
sbig: secret u64
smodes: secret [Mode; 4]
stagged: secret [Tagged; 4]
scfgs: secret [Cfg; 4]
";

const RUNTIME: &str = "fn pick(ms: &[Mode; 4], cs: &[Cfg; 4], k: u32, out: &mut u32) {
  if ms[k] == Mode::B { out += 1 << 20 }
  if cs[k].mode == Mode::B { out += 1 << 21 }
  with { let e = ms[k]; let d: Mode = cs[k].inner.mode } do {
    if e == Mode::B && d == Mode::B { out += 1 << 22 }
  }
}
fn main() {
  if modes[i] == Mode::B { x += 1 }
  if modes[1] != Mode::A { x += 1 << 1 }
  if Mode::B == modes[i] { x += 1 << 2 }
  if cfgs[i].mode == Mode::B { x += 1 << 3 }
  if cfgs[i].inner.mode == Mode::B { x += 1 << 4 }
  if modes[i] == cfgs[i].mode { x += 1 << 5 }
  with { let e = modes[i] } do { if e == Mode::B { x += 1 << 6 } }
  with { let e = cfgs[i].mode } do { if e == Mode::B { x += 1 << 7 } }
  with { let r: [Mode; 4] = modes } do { if r[1] == Mode::B { x += 1 << 8 } }
  with { let e: Mode = cfgs[i].mode } do { if e == Mode::B { x += 1 << 9 } }
  with { let inner: Inner = cfgs[i].inner } do {
    big += inner.w
    neg += inner.s
    if inner.ok { x += 1 << 10 }
    if inner.mode == Mode::B { x += 1 << 11 }
  }
  with { let deep: Mode = cfgs[i].inner.mode } do { if deep == Mode::B { x += 1 << 12 } }
  with { let t: Tagged = cfgs[i].tagged } do { if let Tagged::On(v) = t { x += v << 13 } }
  local t: Tagged = cfgs[i].tagged { if let Tagged::On(v) = t { x += v << 15 } } delocal t = cfgs[i].tagged
  with { let e: lib::Mode = lib_cfgs[i].mode } do { if e == lib::Mode::B { x += 1 << 17 } }
  with { let inner: lib::Inner = lib_cfgs[i].inner } do { big += inner.w }
  if lib_modes[i] == lib::Mode::B { x += 1 << 18 }
  if lib_cfgs[i].mode == lib::Mode::B { x += 1 << 19 }
  cant pick(&modes, &cfgs, i, &mut x)
}
// run: {} -> { x = 32 } with fuel 65536 with budget 65536
// run: { i = 1, modes[1].tag = 1 } -> { x = 1048903, i = 1, modes[1].tag = 1 } with fuel 65536 with budget 65536
// run: { i = 1, modes[1].tag = 1, cfgs[1].mode.tag = 1, cfgs[1].tagged.tag = 1, cfgs[1].tagged.p0 = 3, cfgs[1].inner.w = 4294967298, cfgs[1].inner.s = 5, cfgs[1].inner.ok = 1, cfgs[1].inner.mode.tag = 1, lib_modes[1].tag = 1, lib_cfgs[1].mode.tag = 1, lib_cfgs[1].inner.w = 7 } -> { x = 8388607, i = 1, big = 4294967305, neg = 5, modes[1].tag = 1, cfgs[1].mode.tag = 1, cfgs[1].tagged.tag = 1, cfgs[1].tagged.p0 = 3, cfgs[1].inner.w = 4294967298, cfgs[1].inner.s = 5, cfgs[1].inner.ok = 1, cfgs[1].inner.mode.tag = 1, lib_modes[1].tag = 1, lib_cfgs[1].mode.tag = 1, lib_cfgs[1].inner.w = 7 } with fuel 65536 with budget 65536
// run: { i = 3, modes[3].tag = 1, cfgs[3].inner.mode.tag = 1 } -> { x = 5249109, i = 3, modes[3].tag = 1, cfgs[3].inner.mode.tag = 1 } with fuel 65536 with budget 65536
// run: { i = 4 } -> stop SAssert with fuel 65536 with budget 65536
";

const KEPT: &str = "fn main() {
  with { let e: secret Mode = smodes[i] } do { sout ^= e.tag }
  with { let e: secret Mode = scfgs[i].mode } do { sout ^= e.tag << 1 }
  with { let e: secret Mode = cfgs[i].mode } do { sout ^= e.tag << 2 }
  with { let n: secret Inner = scfgs[i].inner } do { sbig += n.w; sout ^= n.mode.tag << 3 }
  with { let t: secret Tagged = scfgs[i].tagged } do { sout += 1 << 4 }
}
// run: {} -> { sout = 16 } with fuel 65536 with budget 65536
// run: { i = 2, smodes[2].tag = 1, scfgs[2].mode.tag = 1, cfgs[2].mode.tag = 1, scfgs[2].inner.w = 4294967299, scfgs[2].inner.mode.tag = 1, scfgs[2].tagged.tag = 1, scfgs[2].tagged.p0 = 2 } -> { i = 2, sout = 31, sbig = 4294967299, smodes[2].tag = 1, scfgs[2].mode.tag = 1, cfgs[2].mode.tag = 1, scfgs[2].inner.w = 4294967299, scfgs[2].inner.mode.tag = 1, scfgs[2].tagged.tag = 1, scfgs[2].tagged.p0 = 2 } with fuel 65536 with budget 65536
// run: { i = 4 } -> stop SAssert with fuel 65536 with budget 65536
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

fn rejects(dir: &Dir, tag: &str, body: &str, messages: &[&str]) {
    let source = format!("{HEAD}{SECRETS}fn main() {{\n  {body}\n}}\n");
    let result = recant(&["check", &dir.write(&format!("{tag}.rc"), &source)]);
    assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
    let seen = format!("{}{}", result.out, result.err);
    for message in messages {
        assert!(seen.contains(message), "{body}: {seen}");
    }
    assert!(!seen.contains('$'), "{body}: {seen}");
    assert!(!seen.contains("__"), "{body}: {seen}");
}

#[test]
fn indexed_enum_reads_run_both_ways_on_mir_and_emulator() {
    let dir = Dir::new("indexed-enum-reads-runtime");
    passes(&dir.write("main.rc", &format!("{HEAD}{RUNTIME}")));
}

#[test]
fn indexed_enum_reads_stop_out_of_bounds_in_both_directions() {
    let dir = Dir::new("indexed-enum-reads-bounds");
    let main = dir.write("main.rc", &format!("{HEAD}{RUNTIME}"));
    let kept = dir.write("kept.rc", &format!("{HEAD}{SECRETS}{KEPT}"));
    for path in [&main, &kept] {
        for engine in ["mir", "emu"] {
            for flags in [
                &[][..],
                &["--opt"],
                &["--backward"],
                &["--opt", "--backward"],
            ] {
                let mut args = vec!["run", path, "--set", "i=4", "--engine", engine];
                args.extend(flags);
                let run = recant(&args);
                assert_eq!(run.code, Exit::Stop, "{args:?}: {run:?}");
                assert_eq!(run.out.trim(), "stop SAssert", "{args:?}: {run:?}");
            }
        }
    }
}

#[test]
fn indexed_enum_reads_keep_secret_copies() {
    let dir = Dir::new("indexed-enum-reads-kept");
    passes(&dir.write("main.rc", &format!("{HEAD}{SECRETS}{KEPT}")));
}

#[test]
fn indexed_enum_reads_keep_nominal_identity() {
    let dir = Dir::new("indexed-enum-reads-nominal");
    for (tag, body) in [
        ("other", "if modes[i] == Other::X { x += 1 }"),
        ("literal", "if modes[i] == 1 { x += 1 }"),
        ("sum", "x += modes[i] + 1"),
        ("word", "x += cfgs[i].mode"),
        ("order", "if modes[i] < Mode::B { x += 1 }"),
        ("imported", "if lib_modes[i] == Mode::B { x += 1 }"),
        ("local", "if modes[i] == lib::Mode::B { x += 1 }"),
        ("field", "if lib_cfgs[i].mode == Mode::B { x += 1 }"),
        (
            "copy",
            "with { let r: [Mode; 4] = modes } do { if r[1] == Other::Y { x += 1 } }",
        ),
        (
            "typed-other",
            "with { let e: Other = cfgs[i].mode } do { x += 1 }",
        ),
        (
            "typed-imported",
            "with { let e: lib::Mode = cfgs[i].mode } do { x += 1 }",
        ),
        (
            "typed-local",
            "with { let e: Mode = lib_cfgs[i].mode } do { x += 1 }",
        ),
        (
            "typed-record",
            "with { let n: lib::Inner = cfgs[i].inner } do { x += 1 }",
        ),
        (
            "typed-twin",
            "with { let n: Twin = cfgs[i].inner } do { x += 1 }",
        ),
        (
            "typed-tagged",
            "with { let e: Mode = cfgs[i].tagged } do { x += 1 }",
        ),
        (
            "typed-scalar",
            "with { let e: Mode = cfgs[i].n } do { x += 1 }",
        ),
        (
            "typed-leaf",
            "with { let e: Mode = cfgs[i].mode.tag } do { x += 1 }",
        ),
        (
            "typed-absent",
            "with { let e: Mode = cfgs[i].absent } do { x += 1 }",
        ),
    ] {
        rejects(&dir, tag, body, &["R-WF-027"]);
    }
    for (tag, body) in [
        ("element", "if tagged[i] == Tagged::Off { x += 1 }"),
        ("field", "if cfgs[i].tagged == Tagged::Off { x += 1 }"),
        ("let", "with { let e = cfgs[i].tagged } do { x += 1 }"),
        ("record", "if cfgs[i].inner == Mode::B { x += 1 }"),
    ] {
        rejects(&dir, &format!("payload-{tag}"), body, &["R-WF-016"]);
    }
}

#[test]
fn indexed_enum_reads_keep_secrets_out_of_public_flow() {
    let dir = Dir::new("indexed-enum-reads-secret");
    for (tag, body, code, name) in [
        (
            "index",
            "if modes[si] == Mode::B { x += 1 }",
            "R-SEC-002",
            "reads secret `si`",
        ),
        (
            "field-index",
            "if cfgs[si].mode == Mode::B { x += 1 }",
            "R-SEC-002",
            "reads secret `si`",
        ),
        (
            "typed-index",
            "with { let e: Mode = cfgs[si].mode } do { x += 1 }",
            "R-SEC-002",
            "reads secret `si`",
        ),
        (
            "branch",
            "if smodes[i] == Mode::B { x += 1 }",
            "R-SEC-001",
            "reads secret `smodes`",
        ),
        (
            "field-branch",
            "if scfgs[i].mode == Mode::B { x += 1 }",
            "R-SEC-001",
            "reads secret `scfgs.mode`",
        ),
        (
            "let",
            "with { let e = smodes[i] } do { x += 1 }",
            "R-SEC-004",
            "public `e` from secret `smodes`",
        ),
        (
            "field-let",
            "with { let e = scfgs[i].mode } do { x += 1 }",
            "R-SEC-004",
            "public `e` from secret `scfgs.mode`",
        ),
        (
            "typed",
            "with { let e: Mode = scfgs[i].mode } do { x += 1 }",
            "R-SEC-004",
            "public `e` from secret `scfgs.mode.tag`",
        ),
        (
            "typed-record",
            "with { let n: Inner = scfgs[i].inner } do { x += 1 }",
            "R-SEC-004",
            "public `n.w` from secret `scfgs.inner.w`",
        ),
        (
            "match",
            "match smodes[i] { Mode::A => {}, Mode::B => { sout += 1 } }",
            "R-SEC-001",
            "the tag of this match reads secret `smodes.tag`",
        ),
        (
            "match-payload",
            "match stagged[i] { Tagged::Off => {}, Tagged::On(v) => { sout += v } }",
            "R-SEC-001",
            "the tag of this match reads secret `stagged.tag`",
        ),
        (
            "if-let",
            "if let Tagged::On(v) = stagged[i] { sout += v }",
            "R-SEC-001",
            "the tag of this match reads secret `stagged.tag`",
        ),
    ] {
        rejects(&dir, tag, body, &[code, name]);
    }
}

#[test]
fn indexed_enum_reads_keep_uncomputation_exact() {
    let dir = Dir::new("indexed-enum-reads-uncompute");
    for (tag, body, name) in [
        (
            "source",
            "with { let e = modes[i] } do { modes[0].tag += 1 }",
            "writes `modes.tag`, which its setup reads",
        ),
        (
            "index",
            "with { let e = modes[i] } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "local",
            "with { let e = modes[i] } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "field-source",
            "with { let e = cfgs[i].mode } do { cfgs[0].mode.tag += 1 }",
            "writes `cfgs.mode.tag`, which its setup reads",
        ),
        (
            "typed-source",
            "with { let e: Mode = cfgs[i].mode } do { cfgs[0].mode.tag += 1 }",
            "writes `cfgs.mode.tag`, which its setup reads",
        ),
        (
            "typed-index",
            "with { let e: Mode = cfgs[i].mode } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "typed-local",
            "with { let e: Mode = cfgs[i].mode } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "record-source",
            "with { let n: Inner = cfgs[i].inner } do { cfgs[1].inner.w += 1 }",
            "writes `cfgs.inner.w`, which its setup reads",
        ),
        (
            "imported-source",
            "with { let n: lib::Inner = lib_cfgs[i].inner } do { lib_cfgs[1].inner.w += 1 }",
            "writes `lib_cfgs.inner.w`, which its setup reads",
        ),
    ] {
        rejects(&dir, tag, body, &["R-WF-028", name]);
    }
}

#![doc = "Variant-aware enum payload generation and shrinking in `recant fuzz`, through the real binary."]

use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::path::Path;

const DECLS: &str = "edition \"2027\"
enum Mode { A, B }
struct Top { mode: Mode, ok: bool, b: u8, s: i8, w: u64 }
enum Tri { Off, Wrap(Top) }
";

const DIRECT: &str = "t: Tri
out: u32
nb: u8
ns: i8
wide: u64
fn main() {
  match t {
    Tri::Off => {},
    Tri::Wrap(o) => {
      match o.mode { Mode::A => { out += 1 }, Mode::B => { out += 2 } };
      if o.ok { out += 4 };
      nb += o.b;
      ns += o.s;
      wide += o.w
    }
  }
}
";

const PLACES: &str = "struct In { tri: Tri }
struct Cfg { tri: Tri, inner: In }
cfg: Cfg
ts: [Tri; 2]
cfgs: [Cfg; 2]
k: u32
out: u32
fn look(t: &Tri, acc: &mut u32) {
  match t {
    Tri::Off => {},
    Tri::Wrap(o) => { match o.mode { Mode::A => { acc += 1 }, Mode::B => { acc += 2 } }; if o.ok { acc += 4 } }
  }
}
fn main()
  requires k < 2
{
  cant look(&cfg.tri, &mut out)
  cant look(&cfg.inner.tri, &mut out)
  match ts[k] { Tri::Off => {}, Tri::Wrap(o) => { match o.mode { Mode::A => { out += 1 }, Mode::B => { out += 2 } }; if o.ok { out += 4 } } }
  match cfgs[k].tri { Tri::Off => {}, Tri::Wrap(o) => { match o.mode { Mode::A => { out += 1 }, Mode::B => { out += 2 } }; if o.ok { out += 4 } } }
}
";

const NESTED: &str = "struct Flag { f: bool, md: Mode }
enum Inner { Zero, Val(Flag) }
struct Holder { inner: Inner, n: u8 }
enum Outer { Idle, Hold(Holder) }
ou: Outer
out: u32
fn main() {
  match ou {
    Outer::Idle => {},
    Outer::Hold(h) => {
      match h.inner {
        Inner::Zero => { out += 8 },
        Inner::Val(fl) => { if fl.f { out += 16 }; match fl.md { Mode::A => {}, Mode::B => { out += 32 } } }
      }
    }
  }
}
";

const RETAG: &str = "t: Tri
x: u32
fn main()
  requires t.tag == 0
{
  retag t: Tri::Off -> Tri::Wrap
  x += 1
}
";

const BUG: &str = "t: Tri
out: u32
fn main()
  ensures out == old(out)
{
  match t {
    Tri::Off => {},
    Tri::Wrap(o) => { match o.mode { Mode::A => {}, Mode::B => { if o.ok { out += 100 } } } }
  }
}
";

const PICK: &str = "edition \"2027\"
enum Pick { Off, Low(bool, u8), High(u32, u32) }
p: Pick
out: u32
nb: u8
fn main()
  ensures out == old(out)
{
  match p {
    Pick::Off => {},
    Pick::Low(f, b) => { if f { out += 1 }; nb += b },
    Pick::High(a, c) => { out += 1 }
  }
}
";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
struct Top { mode: Mode, ok: bool }
enum Tri { Off, Wrap(Top) }
";

const IMPORTER: &str = "edition \"2027\"
import \"lib.rc\" as lib
t: lib::Tri
out: u32
fn main() {
  match t { lib::Tri::Off => {}, lib::Tri::Wrap(o) => { match o.mode { lib::Mode::A => {}, lib::Mode::B => { out += 2 } }; if o.ok { out += 1 } } }
}
";

fn project(tag: &str, files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new(tag);
    std::fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in files {
        std::fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn fuzz(dir: &Path, extra: &[&str]) -> Ran {
    let mut args = vec![
        "fuzz",
        "main.rc",
        "--seed",
        "7",
        "--iterations",
        "32",
        "--engine",
        "both",
    ];
    args.extend_from_slice(extra);
    recant_in(dir, &args)
}

fn passes(tag: &str, files: &[(&str, &str)]) {
    let p = project(tag, files);
    for opt in [&[][..], &["--opt"][..]] {
        let r = fuzz(p.path(), opt);
        assert_eq!(r.code, Exit::Ok, "{tag} {opt:?}: {r:?}");
        assert!(r.out.starts_with("PASS "), "{tag} {opt:?}: {r:?}");
    }
}

fn shrunk(r: &Ran) -> Vec<u32> {
    let line = r
        .out
        .lines()
        .find_map(|l| l.strip_prefix("shrunk start store: ["))
        .unwrap_or_else(|| panic!("{r:?}"));
    let body = line.strip_suffix(']').unwrap();
    body.split(", ").map(|w| w.parse().unwrap()).collect()
}

#[test]
fn fuzz_enum_payloads_pass_for_well_formed_struct_payloads_without_pins() {
    passes(
        "enum-payload-direct",
        &[("main.rc", &format!("{DECLS}{DIRECT}"))],
    );
    passes(
        "enum-payload-places",
        &[("main.rc", &format!("{DECLS}{PLACES}"))],
    );
}

#[test]
fn fuzz_enum_payloads_shape_nested_tagged_enums_and_imported_payload_enums() {
    passes(
        "enum-payload-nested",
        &[("main.rc", &format!("{DECLS}{NESTED}"))],
    );
    passes(
        "enum-payload-import",
        &[("lib.rc", LIB), ("main.rc", IMPORTER)],
    );
}

#[test]
fn fuzz_enum_payloads_zero_unused_words_so_retag_from_a_unit_variant_passes() {
    passes(
        "enum-payload-retag",
        &[("main.rc", &format!("{DECLS}{RETAG}"))],
    );
    let p = project(
        "enum-payload-retag-pin",
        &[("main.rc", &format!("{DECLS}{RETAG}"))],
    );
    let r = fuzz(p.path(), &["--set", "t.p0=5"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("SAssert"), "{r:?}");
}

#[test]
fn fuzz_enum_payloads_still_catch_a_real_bug_and_shrink_to_a_valid_state() {
    let p = project("enum-payload-bug", &[("main.rc", &format!("{DECLS}{BUG}"))]);
    let r = fuzz(p.path(), &[]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("ensures"), "{r:?}");
    assert_eq!(shrunk(&r), [1, 1, 1, 0, 0, 0, 0, 0], "{r:?}");
}

#[test]
fn fuzz_enum_payloads_shrinking_a_tag_keeps_the_new_variant_well_formed() {
    let p = project("enum-payload-pick", &[("main.rc", PICK)]);
    for seed in ["1", "7", "42"] {
        let r = recant_in(
            p.path(),
            &["fuzz", "main.rc", "--seed", seed, "--engine", "both"],
        );
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        assert!(r.out.contains("ensures"), "{r:?}");
        let words = shrunk(&r);
        match words[0] {
            1 => assert!(words[1] == 1 && words[2] <= 255, "{r:?}"),
            2 => {}
            _ => panic!("{r:?}"),
        }
        assert_eq!(words[3..], [0, 0], "{r:?}");
    }
}

#[test]
fn fuzz_enum_payloads_explicit_pins_override_clamping() {
    let p = project(
        "enum-payload-pins",
        &[("main.rc", &format!("{DECLS}{DIRECT}"))],
    );
    for pins in [&["t.tag=2"][..], &["t.tag=Tri::Wrap", "t.p0=5"][..]] {
        let args: Vec<_> = pins.iter().flat_map(|s| ["--set", s]).collect();
        let r = fuzz(p.path(), &args);
        assert_eq!(r.code, Exit::Diagnostics, "{pins:?}: {r:?}");
        assert!(r.out.contains("SAssert"), "{pins:?}: {r:?}");
    }
    let r = fuzz(p.path(), &["--set", "t.tag=Tri::Wrap", "--set", "t.p0=1"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.starts_with("PASS "), "{r:?}");
}

//! One loaded module for one file (#2150): a module that the program reaches
//! along two import paths is one module, so its types, constants and
//! procedures are the same along each path, on the real `recant` binary.

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

const POINT: &str = "edition \"2027\"\nstruct P { x: u32, y: u32 }\n";

const SUM: &str = "edition \"2027\"\nimport \"a.rc\" as a\nfn sum(out: &mut u32, p: &a::P) { out += p.x + p.y }\n";

const SHARED: &str = "edition \"2027\"
const N = 2
struct P { x: u32, y: u32 }
enum Mode { Idle, Add(u32) }
struct Ring<const K: u32> { buf: [u32; K], head: u32 }
impl P {
  const DIMS = 2
  fn total(&self, out: &mut u32) { out += self.x + self.y }
}
impl<const K: u32> Ring<K> {
  const CAP = K
}
fn bump(p: &mut P) { p.x += N }
";

const USER: &str = "edition \"2027\"
import \"a.rc\" as a
type Pt = a::P
fn sum(out: &mut u32, p: &a::P) { out += p.x + p.y }
fn mode(out: &mut u32, md: &a::Mode) { match md { a::Mode::Idle => {}, a::Mode::Add(v) => { out += v } } }
fn set(md: &mut a::Mode) { md.tag ^= a::Mode::Add }
fn pts(out: &mut u32, ps: &[a::P; a::N]) { out += ps[1].x }
fn method(out: &mut u32, p: &a::P) { cant p.total(&mut out) }
fn ring(out: &mut u32, r: &a::Ring<2>) { out += r.buf[1] }
fn dims(out: &mut u32) { out += a::P::DIMS }
fn cap(out: &mut u32) { out += a::Ring::<2>::CAP }
fn konst(out: &mut u32) { out += a::N }
fn is_n(out: &mut u32, v: &u32) { match v { a::N => { out += 1 }, _ => {} } }
";

/// A directory of `.rc` files, removed when dropped.
struct Dir(Temp);

impl Dir {
    fn new(tag: &str, files: &[(&str, &str)]) -> Dir {
        let dir = Temp::new(tag);
        std::fs::create_dir_all(dir.path()).unwrap();
        for (name, src) in files {
            std::fs::write(dir.path().join(name), src).unwrap();
        }
        Dir(dir)
    }

    /// Write `main.rc` and give its path.
    fn main(&self, src: &str) -> PathBuf {
        let path = self.0.path().join("main.rc");
        std::fs::write(&path, src).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.path());
    }
}

/// `recant check` and `recant run --engine both` pass, the engines agree
/// on `store`, and recant-syntax accepts the program.
fn runs(main: &Path, set: &[&str], store: &str) {
    let src = std::fs::read_to_string(main).unwrap();
    if let Err(ds) = recant_syntax::parse_file_checked(main, &src) {
        panic!("{src}: {ds:?}");
    }
    let file = main.to_str().unwrap();
    let check = recant(&["check", file]);
    assert_eq!(check.code, Exit::Ok, "{src}: {check:?}");
    let mut args = vec!["run", file, "--engine", "both"];
    for path in set {
        args.extend(["--set", path]);
    }
    let run = recant(&args);
    assert_eq!(run.code, Exit::Ok, "{src}: {run:?}");
    for line in [format!("mir: {store}"), format!("emu: {store}")] {
        assert!(run.out.contains(&line), "{src}: {line}: {run:?}");
    }
    assert!(run.out.contains("engines: match"), "{src}: {run:?}");
}

/// `recant check` refuses the program with `code` and `message`, and no
/// private scope (`$0::`, `$1::`) shows in the output.
fn refused(main: &Path, code: &str, message: &str) {
    let check = recant(&["check", main.to_str().unwrap()]);
    assert_eq!(check.code, Exit::Diagnostics, "{check:?}");
    let text = format!("{}{}", check.out, check.err);
    assert!(text.contains(code) && text.contains(message), "{check:?}");
    assert!(
        !text.contains("$0::") && !text.contains("$1::"),
        "{check:?}"
    );
}

#[test]
fn import_identity_issue_program_in_both_import_orders() {
    let dir = Dir::new("import-identity-issue", &[("a.rc", POINT), ("b.rc", SUM)]);
    for imports in [
        "import \"a.rc\" as a\nimport \"b.rc\" as b",
        "import \"b.rc\" as b\nimport \"a.rc\" as a",
    ] {
        let main = dir.main(&format!(
            "edition \"2027\"\n{imports}\np: a::P\nout: u32\nfn main() {{\n  cant b::sum(&mut out, &p)\n}}\n"
        ));
        runs(&main, &["p.x=3", "p.y=4"], "[3, 4, 7]");
    }
}

#[test]
fn import_identity_diamond_passes_a_value_between_two_importers() {
    let give =
        "edition \"2027\"\nimport \"a.rc\" as a\nfn give(p: &mut a::P) { cant a::bump(&mut p) }\n";
    let dir = Dir::new(
        "import-identity-diamond",
        &[("a.rc", SHARED), ("b.rc", USER), ("c.rc", give)],
    );
    let main = dir.main("edition \"2027\"\nimport \"b.rc\" as b\nimport \"c.rc\" as c\np: b::Pt\nout: u32\nfn main() {\n  cant c::give(&mut p)\n  cant b::sum(&mut out, &p)\n}\n");
    runs(&main, &[], "[2, 0, 2]");
}

#[test]
fn import_identity_enum_record_array_method_and_const_generics_across_two_paths() {
    let dir = Dir::new("import-identity-all", &[("a.rc", SHARED), ("b.rc", USER)]);
    let main = dir.main(
        "edition \"2027\"
import \"a.rc\" as a
import \"b.rc\" as b
p: a::P
ps: [a::P; 2]
md: a::Mode
r: a::Ring<2>
v: u32
out: u32
fn main() {
  p.x += 3
  p.y += 4
  ps[1].x += 5
  r.buf[1] += 6
  v += 2
  cant b::set(&mut md)
  cant b::sum(&mut out, &p)
  cant b::mode(&mut out, &md)
  cant b::pts(&mut out, &ps)
  cant b::method(&mut out, &p)
  cant b::ring(&mut out, &r)
  cant b::dims(&mut out)
  cant b::cap(&mut out)
  cant b::konst(&mut out)
  cant b::is_n(&mut out, &v)
  cant p.total(&mut out)
}
",
    );
    runs(
        &main,
        &[],
        "[3, 4, 1, 0, 0, 2, 39, 0, 0, 0, 0, 0, 5, 0, 0, 0, 6]",
    );
}

#[test]
fn import_identity_unaliased_root_import_shares_the_root_namespace() {
    let dir = Dir::new("import-identity-flat", &[("a.rc", SHARED), ("b.rc", USER)]);
    for imports in [
        "import \"a.rc\"\nimport \"b.rc\" as b",
        "import \"b.rc\" as b\nimport \"a.rc\"",
    ] {
        let main = dir.main(&format!(
            "edition \"2027\"\n{imports}\np: P\nmd: Mode\nv: u32\nw: u32\nout: u32\nfn main() {{\n  p.x += 3\n  v += 2\n  w += 3\n  cant b::set(&mut md)\n  cant b::sum(&mut out, &p)\n  cant b::mode(&mut out, &md)\n  cant b::konst(&mut out)\n  cant b::is_n(&mut out, &v)\n  cant b::is_n(&mut out, &w)\n  cant b::dims(&mut out)\n}}\n"
        ));
        runs(&main, &[], "[3, 0, 1, 0, 2, 3, 8]");
    }
}

/// An import with no alias inside a module is that module's own copy of
/// the file, under the module's prefix: its types are not the types of the
/// root's import or of another module's aliased import, in each order of
/// the root imports.
#[test]
fn import_identity_unaliased_module_import_keeps_its_own_copy() {
    let flat = "edition \"2027\"\nimport \"a.rc\"\nfn sum(out: &mut u32, p: &P) { out += p.x + p.y }\nfn mk(p: &mut P) { p.x += 1 }\n";
    let dir = Dir::new(
        "import-identity-flat-module",
        &[("a.rc", POINT), ("b.rc", flat), ("c.rc", SUM)],
    );
    let main = dir.main("edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\np: a::P\nout: u32\nfn main() {\n  cant b::sum(&mut out, &p)\n}\n");
    refused(
        &main,
        "R-WF-020",
        "argument `p` has type `struct a::P`, expected `struct b::P`",
    );
    for imports in [
        "import \"b.rc\" as b\nimport \"c.rc\" as c",
        "import \"c.rc\" as c\nimport \"b.rc\" as b",
    ] {
        let main = dir.main(&format!(
            "edition \"2027\"\n{imports}\np: b::P\nout: u32\nfn main() {{\n  cant b::mk(&mut p)\n  cant c::sum(&mut out, &p)\n}}\n"
        ));
        refused(
            &main,
            "R-WF-020",
            "argument `p` has type `struct b::P`, expected `struct a::P`",
        );
    }
}

#[test]
fn import_identity_two_files_with_equal_struct_names_stay_two_types() {
    let dir = Dir::new(
        "import-identity-distinct",
        &[
            ("a.rc", POINT),
            ("x.rc", POINT),
            ("b.rc", &SUM.replace("a.rc", "x.rc")),
        ],
    );
    let main = dir.main("edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\np: a::P\nout: u32\nfn main() {\n  cant b::sum(&mut out, &p)\n}\n");
    mismatch(
        &main,
        "7:26",
        "argument `p` has type `struct a::P (a.rc)`, expected `struct a::P (x.rc)` for parameter `p` of `b::sum`",
    );
}

const TYPES: &str = "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum Mode { Idle, Add(u32) }\n";

const TAKES: &str = "edition \"2027\"
import \"y.rc\" as lib
fn sum(out: &mut u32, p: &lib::P) { out += p.x + p.y }
fn mode(out: &mut u32, md: &lib::Mode) { match md { lib::Mode::Idle => {}, lib::Mode::Add(v) => { out += v } } }
fn pts(out: &mut u32, ps: &[lib::P; 2]) { out += ps[1].x }
";

/// `recant check` refuses `main` with exactly this R-WF-020 `message` at
/// `at`, and no private scope shows in the output.
fn mismatch(main: &Path, at: &str, message: &str) {
    let check = recant(&["check", main.to_str().unwrap()]);
    assert_eq!(check.code, Exit::Diagnostics, "{check:?}");
    let text = format!("{}{}", check.out, check.err);
    let line = format!("{}:{at}: R-WF-020 struct-kind: {message}\n", main.display());
    assert!(text.contains(&line), "{line}{check:?}");
    assert!(!text.contains('$'), "{check:?}");
}

/// Two modules import two files under one alias `lib`: a struct, an enum
/// and an array of records of the two files print with the file of each.
/// A module's import with no alias of one file under two such aliases
/// names the module that holds each copy.
#[test]
fn import_identity_equal_names_from_two_modules_name_their_files() {
    let alias = "edition \"2027\"\nimport \"x.rc\" as lib\ntype Pt = lib::P\ntype Md = lib::Mode\n";
    let dir = Dir::new(
        "import-identity-equal-names",
        &[
            ("x.rc", TYPES),
            ("y.rc", TYPES),
            ("a.rc", alias),
            ("b.rc", TAKES),
            ("z.rc", "edition \"2027\"\nstruct Z { v: u32 }\n"),
            ("xz.rc", "edition \"2027\"\nimport \"z.rc\"\n"),
            ("yz.rc", "edition \"2027\"\nimport \"z.rc\"\n"),
            (
                "d.rc",
                "edition \"2027\"\nimport \"xz.rc\" as lib\ntype Zt = lib::Z\n",
            ),
            (
                "e.rc",
                "edition \"2027\"\nimport \"yz.rc\" as lib\nfn take(out: &mut u32, z: &lib::Z) { out += z.v }\n",
            ),
        ],
    );
    let head = "edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\n";
    for (decl, call, at, message) in [
        (
            "p: a::Pt",
            "b::sum(&mut out, &p)",
            "7:26",
            "argument `p` has type `struct lib::P (x.rc)`, expected `struct lib::P (y.rc)` for parameter `p` of `b::sum`",
        ),
        (
            "md: a::Md",
            "b::mode(&mut out, &md)",
            "7:27",
            "argument `md` has type `struct enum lib::Mode (x.rc)`, expected `struct enum lib::Mode (y.rc)` for parameter `md` of `b::mode`",
        ),
        (
            "ps: [a::Pt; 2]",
            "b::pts(&mut out, &ps)",
            "7:26",
            "argument `ps` has type `struct [lib::P (x.rc);2]`, expected `struct [lib::P (y.rc);2]` for parameter `ps` of `b::pts`",
        ),
    ] {
        let main = dir.main(&format!(
            "{head}{decl}\nout: u32\nfn main() {{\n  cant {call}\n}}\n"
        ));
        mismatch(&main, at, message);
    }
    let main = dir.main("edition \"2027\"\nimport \"d.rc\" as d\nimport \"e.rc\" as e\nz: d::Zt\nout: u32\nfn main() {\n  cant e::take(&mut out, &z)\n}\n");
    mismatch(
        &main,
        "7:27",
        "argument `z` has type `struct lib::Z (z.rc via xz.rc)`, expected `struct lib::Z (z.rc via yz.rc)` for parameter `z` of `e::take`",
    );
}

/// The root and a module import two files under one alias `lib`, and two
/// such types meet inside an imported module: each prints with its file.
#[test]
fn import_identity_equal_names_from_the_root_and_inside_a_module_name_their_files() {
    let inner = "edition \"2027\"\nimport \"x.rc\" as lib\nimport \"b.rc\" as b\ntype Pt = lib::P\nfn go(out: &mut u32, p: &lib::P) { cant b::sum(&mut out, &p) }\n";
    let dir = Dir::new(
        "import-identity-equal-root",
        &[
            ("x.rc", TYPES),
            ("y.rc", TYPES),
            ("b.rc", TAKES),
            ("c.rc", inner),
        ],
    );
    let main = dir.main("edition \"2027\"\nimport \"x.rc\" as lib\nimport \"b.rc\" as b\np: lib::P\nout: u32\nfn main() {\n  cant b::sum(&mut out, &p)\n}\n");
    mismatch(
        &main,
        "7:26",
        "argument `p` has type `struct lib::P (x.rc)`, expected `struct lib::P (y.rc)` for parameter `p` of `b::sum`",
    );
    let main = dir.main("edition \"2027\"\nimport \"c.rc\" as c\np: c::Pt\nout: u32\nfn main() {\n  cant c::go(&mut out, &p)\n}\n");
    mismatch(
        &main,
        "2:1",
        "in imported file `c.rc` (5:59): argument `p` has type `struct lib::P (x.rc)`, expected `struct lib::P (y.rc)` for parameter `p` of `b::sum`",
    );
}

#[test]
fn import_identity_module_alias_stays_private() {
    let dir = Dir::new("import-identity-private", &[("a.rc", POINT), ("b.rc", SUM)]);
    let main = dir.main("edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\np: b::a::P\nout: u32\nfn main() {\n  cant b::sum(&mut out, &p)\n}\n");
    refused(&main, "R-WF-018", "unknown struct type `b::a::P`");
}

/// One file under two root aliases is two namespaces of the root, so
/// `a1::P` and `a2::P` stay two types; a module's import of that file
/// takes the first root alias in source order (`a1`).
#[test]
fn import_identity_two_root_aliases_keep_two_types_and_modules_take_the_first() {
    let dir = Dir::new(
        "import-identity-two-aliases",
        &[("a.rc", POINT), ("b.rc", SUM)],
    );
    let head = "edition \"2027\"\nimport \"a.rc\" as a1\nimport \"a.rc\" as a2\nimport \"b.rc\" as b\np: a1::P\nq: a2::P\nout: u32\n";
    let main = dir.main(&format!(
        "{head}fn main() {{\n  cant b::sum(&mut out, &p)\n}}\n"
    ));
    runs(&main, &["p.x=3", "p.y=4"], "[3, 4, 0, 0, 7]");
    let main = dir.main(&format!(
        "{head}fn main() {{\n  cant b::sum(&mut out, &q)\n}}\n"
    ));
    refused(
        &main,
        "R-WF-020",
        "argument `q` has type `struct a2::P`, expected `struct a1::P`",
    );
}

#[test]
fn import_identity_shared_procedures_are_compiled_once() {
    let inc = "edition \"2027\"\nconst N = 2\nfn inc(x: &mut u32) { x += N }\n";
    let go = "edition \"2027\"\nimport \"a.rc\" as a\nfn go(x: &mut u32) { cant a::inc(&mut x) }\n";
    let dir = Dir::new("import-identity-once", &[("a.rc", inc), ("b.rc", go)]);
    let main = dir.main("edition \"2027\"\nimport \"a.rc\" as a\nimport \"b.rc\" as b\nx: u32\nfn main() {\n  cant a::inc(&mut x)\n  cant b::go(&mut x)\n}\n");
    runs(&main, &[], "[4]");
    let cost = recant(&["cost", main.to_str().unwrap(), "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    for name in ["main", "a::inc__x", "b::go__x"] {
        let entry = format!("{{\"name\":\"{name}\",\"worst\"");
        assert_eq!(cost.out.matches(&entry).count(), 1, "{name}: {cost:?}");
    }
    assert_eq!(cost.out.matches("\"worst\"").count(), 3, "{cost:?}");
    assert!(!cost.out.contains("$0::"), "{cost:?}");
}

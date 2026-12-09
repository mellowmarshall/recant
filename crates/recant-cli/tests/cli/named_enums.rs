#![doc = "Named enum variants in `--set`, run stores, `fuzz`, `debug` conditions and `repl :set`, and fuzz tag bounds for enum arrays, through the real binary."]

use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

const LIB: &str = "edition \"2027\"\nenum Mode { X, Y, Z }\nenum Tagged { Off, On(u32) }\n";

const MAIN: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B, C }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged }
mv: Mode
ov: Other
t: Tagged
lib_mv: lib::Mode
lib_t: lib::Tagged
modes: [Mode; 4]
lib_modes: [lib::Mode; 2]
tagged: [Tagged; 4]
cfg: Cfg
cfgs: [Cfg; 2]
pairs: [(Mode, u32); 2]
pair: (Mode, u32)
i: u32
out: u32
fn main() {
  match mv { Mode::A => {}, Mode::B => { out += 1 }, Mode::C => { out += 2 } }
  match modes[1] { Mode::A => {}, Mode::B => { out += 10 }, Mode::C => { out += 20 } }
  match t { Tagged::Off => {}, Tagged::On(x) => { out += x } }
  match lib_mv { lib::Mode::X => {}, lib::Mode::Y => { out += 100 }, lib::Mode::Z => { out += 200 } }
  match lib_modes[1] { lib::Mode::X => {}, lib::Mode::Y => { out += 300 }, lib::Mode::Z => { out += 400 } }
  out += cfg.mode.tag * 1000 + cfgs[0].inner.mode.tag * 2000 + pairs[0].0.tag * 4000 + pair.0.tag * 8000
  match tagged[i] { Tagged::Off => {}, Tagged::On(x) => { out += x } }
}
";

const GATE: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B, C }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Cfg { mode: Mode }
mv: Mode
ov: Other
t: Tagged
lib_mv: lib::Mode
modes: [Mode; 2]
cfgs: [Cfg; 2]
x: u32
fn main() {
  match modes[0] { Mode::A => {}, Mode::B => { x += 1 }, Mode::C => {} }
  x += cfgs[0].mode.tag
  retag mv: Mode::B -> Mode::C
  x += 1
}
";

struct Project {
    dir: Temp,
}

impl Project {
    fn new(tag: &str, main: &str) -> Project {
        let dir = Temp::new(tag);
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(dir.path().join("lib.rc"), LIB).unwrap();
        std::fs::write(dir.path().join("main.rc"), main).unwrap();
        Project { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn run(&self, args: &[&str]) -> Ran {
        recant_in(self.path(), args)
    }

    fn file(&self, name: &str, src: &str) -> PathBuf {
        let path = self.path().join(name);
        std::fs::write(&path, src).unwrap();
        path
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.path());
    }
}

fn ok(r: Ran) -> String {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

fn usage(r: Ran, needle: &str) {
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains(needle), "want {needle:?} in {:?}", r.err);
}

fn with_sets<'a>(head: &[&'a str], sets: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
    let mut args = head.to_vec();
    for s in sets {
        args.extend(["--set", s]);
    }
    args.extend(tail);
    args
}

fn line_of(src: &str, needle: &str) -> String {
    (src.lines().position(|l| l.contains(needle)).unwrap() + 1).to_string()
}

const SETS: &[&str] = &[
    "mv=Mode::B",
    "modes[1]=Mode::C",
    "t.tag=Tagged::On",
    "t.p0=5",
    "lib_mv=lib::Mode::Y",
    "lib_modes[1]=lib::Mode::Z",
    "cfg.mode=Mode::B",
    "cfgs[0].inner.mode=Mode::B",
    "pairs[0].0=Mode::B",
    "pair.0=Mode::C",
    "tagged[0].tag=Tagged::On",
    "tagged[0].p0=7",
];

#[test]
fn run_sets_unit_enums_and_tags_by_variant_name() {
    let p = Project::new("named-enums-run", MAIN);
    let out = ok(p.run(&with_sets(&["run", "main.rc"], SETS, &["--named"])));
    for want in [
        "mv = { tag: 1 }\n",
        "t = { tag: 1, p0: 5 }\n",
        "lib_mv = { tag: 1 }\n",
        "modes = [{ tag: 0 }, { tag: 2 }, { tag: 0 }, { tag: 0 }]\n",
        "lib_modes = [{ tag: 0 }, { tag: 2 }]\n",
        "tagged = [{ tag: 1, p0: 7 }, ",
        "cfg = { mode: { tag: 1 }, inner: { mode: { tag: 0 } }, tagged: { tag: 0, p0: 0 } }\n",
        "cfgs = [{ mode: { tag: 0 }, inner: { mode: { tag: 1 } }, ",
        "pairs = [({ tag: 1 }, 0), ({ tag: 0 }, 0)]\n",
        "pair = ({ tag: 2 }, 0)\n",
        "out = 23533\n",
    ] {
        assert!(out.contains(want), "want {want:?} in {out}");
    }
    let by_tag = [
        "mv.tag=1",
        "modes[1].tag=2",
        "t.tag=1",
        "t.p0=5",
        "lib_mv.tag=1",
        "lib_modes[1].tag=2",
        "cfg.mode.tag=1",
        "cfgs[0].inner.mode.tag=1",
        "pairs[0].0.tag=1",
        "pair.0.tag=2",
        "tagged[0].tag=1",
        "tagged[0].p0=7",
    ];
    assert_eq!(
        ok(p.run(&with_sets(&["run", "main.rc"], &by_tag, &["--named"]))),
        out
    );
    let mixed = ["mv.tag=Mode::B", "lib_t.tag=lib::Tagged::On", "lib_t.p0=3"];
    let mixed = ok(p.run(&with_sets(&["run", "main.rc"], &mixed, &["--named"])));
    assert!(mixed.contains("mv = { tag: 1 }\nov = { tag: 0 }\nt = { tag: 0, p0: 0 }\nlib_mv = { tag: 0 }\nlib_t = { tag: 1, p0: 3 }\n"), "{mixed}");
}

#[test]
fn run_sets_reject_wrong_enums_unknown_variants_integers_and_payload_enums() {
    let p = Project::new("named-enums-reject", MAIN);
    for (set, needle) in [
        (
            "mv=Other::X",
            "`Other::X` names enum `Other`, not `Mode`: expected `Mode::<Variant>` (A, B, C)",
        ),
        ("ov=Mode::A", "`Mode::A` names enum `Mode`, not `Other`"),
        (
            "lib_mv=Mode::B",
            "`Mode::B` names enum `Mode`, not `lib::Mode`: expected `lib::Mode::<Variant>` (X, Y, Z)",
        ),
        (
            "mv=lib::Mode::Y",
            "`lib::Mode::Y` names enum `lib::Mode`, not `Mode`",
        ),
        ("lib_modes[1]=Mode::C", "names enum `Mode`, not `lib::Mode`"),
        ("mv=Mode::Nope", "`Nope` is not a variant of `Mode`"),
        (
            "mv=1",
            "`mv` is enum `Mode`: give `Mode::<Variant>` or set `mv.tag` to an integer",
        ),
        (
            "modes[0]=0x1",
            "`modes[0]` is enum `Mode`: give `Mode::<Variant>` or set `modes[0].tag`",
        ),
        (
            "mv=B",
            "`B` is not an enum variant: expected `Mode::<Variant>`",
        ),
        ("mv=Mode::", "`Mode::` is not an enum variant"),
        ("mv=::B", "`::B` is not an enum variant"),
        (
            "t=Tagged::On",
            "`t` is `Tagged`, an enum with payload fields: use `t.tag` and payload fields such as `t.p0` instead",
        ),
        (
            "tagged[0]=Tagged::Off",
            "`tagged[0]` is `Tagged`, an enum with payload fields: use `tagged[0].tag`",
        ),
        (
            "cfg.tagged=Tagged::On",
            "`cfg.tagged` is `Tagged`, an enum with payload fields",
        ),
        ("t.tag=Mode::A", "`Mode::A` names enum `Mode`, not `Tagged`"),
        ("t.tag=Tagged::Nope", "`Nope` is not a variant of `Tagged`"),
        (
            "lib_t.tag=Tagged::On",
            "`Tagged::On` names enum `Tagged`, not `lib::Tagged`",
        ),
        ("cfg=Mode::A", "`cfg` is a record: select one scalar field"),
        (
            "out=Mode::A",
            "`Mode::A` is not a decimal or 0x hex integer",
        ),
    ] {
        usage(p.run(&["run", "main.rc", "--set", set]), needle);
    }
}

#[test]
fn run_vectors_take_variants_on_both_engines_and_reject_duplicate_slots() {
    let vector = "// run: { mv = Mode::B, modes[1] = Mode::C, t.tag = Tagged::On, t.p0 = 5 } -> { mv = Mode::B, modes[1] = Mode::C, t.tag = Tagged::On, t.p0 = 5, out = 26 }\n";
    let lib_vector = "// run: { lib_mv = lib::Mode::Z, pair.0 = Mode::B } -> { lib_mv = lib::Mode::Z, pair.0 = Mode::B, out = 8200 }\n";
    let p = Project::new(
        "named-enums-vectors",
        &format!("{MAIN}{vector}{lib_vector}"),
    );
    for opt in [&[][..], &["--opt"][..]] {
        let args = [&["test", "main.rc", "--engine", "both"][..], opt].concat();
        let out = ok(p.run(&args));
        assert!(out.contains("2/2 vectors passed (0 failed)"), "{out}");
    }
    let wrong = "// run: { mv = Mode::B } -> { mv = Mode::C, out = 1 }\n";
    p.file("main.rc", &format!("{MAIN}{wrong}"));
    assert_ne!(p.run(&["test", "main.rc"]).code, Exit::Ok);
    let duplicate = "// run: { mv = Mode::B, mv.tag = 1 } -> { mv = Mode::B, out = 1 }\n";
    p.file("main.rc", &format!("{MAIN}{duplicate}"));
    let r = p.run(&["test", "main.rc"]);
    assert_ne!(r.code, Exit::Ok, "{r:?}");
    let text = format!("{}{}", r.out, r.err);
    assert!(
        text.contains("duplicate path `mv.tag` (same slot as `mv`): give each path once"),
        "{text}"
    );
    let foreign = "// run: { lib_mv = Mode::B } -> { out = 1 }\n";
    p.file("main.rc", &format!("{MAIN}{foreign}"));
    let r = p.run(&["test", "main.rc"]);
    let text = format!("{}{}", r.out, r.err);
    assert!(
        text.contains("`Mode::B` names enum `Mode`, not `lib::Mode`"),
        "{text}"
    );
}

#[test]
fn fuzz_bounds_every_unpinned_enum_tag_including_arrays_and_nested_fields() {
    let p = Project::new("named-enums-fuzz", MAIN);
    let out = ok(p.run(&["fuzz", "main.rc", "--set", "i=0"]));
    assert!(out.starts_with("PASS "), "{out}");
    let out = ok(p.run(&[
        "fuzz",
        "main.rc",
        "--set",
        "i=0",
        "--set",
        "modes[0]=Mode::B",
        "--iterations",
        "64",
    ]));
    assert!(out.starts_with("PASS "), "{out}");
    usage(
        p.run(&[
            "fuzz",
            "main.rc",
            "--set",
            "i=0",
            "--set",
            "modes[0]=Mode::Nope",
        ]),
        "`Nope` is not a variant of `Mode`",
    );
    let guarded = MAIN.replace("fn main() {", "fn main()\n  requires i < 4\n{");
    p.file("guarded.rc", &guarded);
    let out = ok(p.run(&["fuzz", "guarded.rc", "--iterations", "64"]));
    assert!(out.starts_with("PASS "), "{out}");
    let json = ok(p.run(&[
        "fuzz",
        "guarded.rc",
        "--json",
        "--replay",
        "{ mv = Mode::B, tagged[0].tag = Tagged::On, tagged[0].p0 = 4 }",
    ]));
    assert!(json.contains("\"passed\":true"), "{json}");
    usage(
        p.run(&[
            "fuzz",
            "guarded.rc",
            "--replay",
            "{ mv = Mode::B, mv.tag = 1 }",
        ]),
        "duplicate path `mv.tag` (same slot as `mv`)",
    );
    usage(
        p.run(&["fuzz", "guarded.rc", "--replay", "{ mv = 1 }"]),
        "`mv` is enum `Mode`",
    );
}

#[test]
fn debug_conditions_compare_unit_enums_by_variant() {
    let p = Project::new("named-enums-debug", GATE);
    let retag = line_of(GATE, "retag mv");
    let first = line_of(GATE, "match modes[0]");
    let sets = [
        "mv=Mode::B",
        "modes[0]=Mode::B",
        "cfgs[0].mode=Mode::A",
        "lib_mv=lib::Mode::Y",
    ];
    let debug = |commands: &str| {
        p.run(&with_sets(
            &["debug", "main.rc"],
            &sets,
            &["--commands", commands],
        ))
    };
    for cond in [
        format!("{retag} if mv == Mode::C"),
        format!("{retag} if Mode::C == mv"),
        format!("{retag} if mv != Mode::B"),
        format!("{retag} if mv.tag == 2"),
        format!("{retag} if mv.tag == Mode::C"),
        format!("{first} if modes[0] != Mode::A"),
        format!("{first} if cfgs[0].mode == Mode::A"),
        format!("{first} if mv == modes[0]"),
        format!("{first} if lib_mv == lib::Mode::Y"),
        format!("{first} if t.tag == Tagged::Off"),
        format!("{first} if t.tag == 0"),
    ] {
        let out = ok(debug(&format!("break {cond}; continue; quit")));
        assert!(out.contains("hit breakpoint 1"), "{cond}: {out}");
    }
    for cond in [
        format!("{retag} if mv == Mode::A"),
        format!("{first} if modes[0] == Mode::C"),
        format!("{first} if lib_mv != lib::Mode::Y"),
        format!("{first} if t.tag == Tagged::On"),
    ] {
        let out = ok(debug(&format!("break {cond}; continue; quit")));
        assert!(!out.contains("hit breakpoint"), "{cond}: {out}");
    }
    for (cond, needle) in [
        (
            "mv < Mode::C",
            "`<` does not apply to enum `mv`: compare enums with == or !=",
        ),
        ("mv >= modes[0]", "`>=` does not apply to enum `mv`"),
        (
            "mv == Other::X",
            "`Other::X` names enum `Other`, not `Mode`",
        ),
        (
            "lib_mv == Mode::B",
            "`Mode::B` names enum `Mode`, not `lib::Mode`",
        ),
        (
            "mv == 1",
            "type mismatch: `mv` is enum `Mode`: compare it with `Mode::<Variant>`",
        ),
        ("mv == x", "type mismatch: `mv` is enum `Mode`"),
        (
            "mv == ov",
            "type mismatch: `mv` is `Mode` but `ov` is `Other`",
        ),
        (
            "mv == lib_mv",
            "type mismatch: `mv` is `Mode` but `lib_mv` is `lib::Mode`",
        ),
        ("mv == Mode::Nope", "`Nope` is not a variant of `Mode`"),
        (
            "t == Tagged::Off",
            "`t` is `Tagged`, an enum with payload fields",
        ),
        ("x == Mode::A", "`x` is not a unit enum value"),
        (
            "t.tag == Mode::A",
            "`Mode::A` names enum `Mode`, not `Tagged`",
        ),
        (
            "Mode::A == Mode::B",
            "`Mode::A` and `Mode::B` are both variants",
        ),
    ] {
        let out = ok(debug(&format!("break {first} if {cond}; breaks; quit")));
        assert!(out.contains(&format!("error: {needle}")), "{cond}: {out}");
        assert!(out.contains("breakpoints:\nbye"), "{cond}: {out}");
    }
}

#[test]
fn repl_sets_variants_through_the_shared_parser() {
    let p = Project::new("named-enums-repl", GATE);
    let r = p.run(&[
        "repl",
        "--load",
        "main.rc",
        "--commands",
        ":set mv Mode::B; :set t.tag Tagged::On; :set modes[0] Mode::C; :set lib_mv lib::Mode::Z; :set mv 1; :set lib_mv Mode::B; :set t Tagged::On; :run; :store",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for want in [
        "mv = Mode::B (1)\n",
        "t.tag = Tagged::On (1)\n",
        "modes[0] = Mode::C (2)\n",
        "lib_mv = lib::Mode::Z (2)\n",
        "error: `mv`: `mv` is enum `Mode`: give `Mode::<Variant>` or set `mv.tag` to an integer\n",
        "error: `lib_mv`: `Mode::B` names enum `Mode`, not `lib::Mode`",
        "error: `t`: `t` is `Tagged`, an enum with payload fields",
        "mv.tag = 2 (0x00000002)\n",
        "t.tag = 1 (0x00000001)\n",
    ] {
        assert!(r.out.contains(want), "want {want:?} in {}", r.out);
    }
}

#[test]
fn debug_bench_profile_and_diff_start_from_variant_sets() {
    let p = Project::new("named-enums-tools", GATE);
    let sets = ["mv=Mode::B", "modes[0]=Mode::B"];
    let debug = ok(p.run(&with_sets(
        &["debug", "main.rc"],
        &sets,
        &["--commands", "continue; print x; quit"],
    )));
    assert!(debug.contains("x = 2 (0x00000002)"), "{debug}");
    ok(p.run(&with_sets(
        &["bench", "main.rc"],
        &sets,
        &["--iterations", "2", "--warmup", "0"],
    )));
    ok(p.run(&with_sets(&["profile", "main.rc"], &sets, &[])));
    ok(p.run(&with_sets(&["diff", "main.rc", "main.rc"], &sets, &[])));
    usage(
        p.run(&["bench", "main.rc", "--set", "mv=Mode::Q"]),
        "`Q` is not a variant of `Mode`",
    );
    usage(
        p.run(&["debug", "main.rc", "--set", "lib_mv=Mode::B"]),
        "names enum `Mode`, not `lib::Mode`",
    );
}

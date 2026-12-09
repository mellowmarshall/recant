use crate::retag::raw_engines;
use crate::support::{Ran, Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

const SHOWCASE: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct Inner { x: u32, tagged: Tagged }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged, n: u32 }
struct Pt { x: u32, w: u64 }
cfgs: [Cfg; 2]
pts: [Pt; 2]
pairs: [(u32, Tagged); 2]
i: u32
out: u32
seen: u32
fn peek(cs: &[Cfg; 2], k: &u32, o: &mut u32) {
  match cs[k].tagged { Tagged::On(v) => { o += v }, Tagged::Off => { o += 100 } }
  if let Mode::B = cs[k].mode { o += 1000 }
}
fn flip(cs: &mut [Cfg; 2], k: &u32) {
  retag cs[k].mode : Mode::A -> Mode::B
  if let Tagged::On(v) = cs[k].tagged { v += 1 }
}
fn main() {
  match pts[i].x { 0 => { out += 1 }, 1..=9 => { out += 2 }, _ => { out += 3 } }
  match pts[i].w { 0 => { out += 16 }, _ => { out += 32 } }
  match pairs[i].0 { 7 => { out += 256 }, _ => {} }
  match cfgs[i].mode { Mode::A => { out += 4096 }, Mode::B => { out += 8192 } }
  match cfgs[i].tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }
  match cfgs[i].inner.tagged { Tagged::On(w) => { seen += w }, Tagged::Off => { seen += 50 } }
  match pairs[i].1 { Tagged::On(p) => { p += 2 }, Tagged::Off => {} }
  retag cfgs[i].inner.tagged : Tagged::Off -> Tagged::On
  retag pairs[0].1 : Tagged::Off -> Tagged::On
  cant flip(&mut cfgs, &i)
  with { let cs: [Cfg; 2] = cfgs } do {
    match cs[i].tagged { Tagged::On(r) => { seen += r << 8 }, Tagged::Off => {} }
    cant peek(&cs, &i, &mut seen)
  }
}
";

const TAGS: [&str; 8] = [
    "i=1",
    "cfgs[1].mode.tag=0",
    "cfgs[1].tagged.tag=1",
    "cfgs[1].inner.tagged.tag=0",
    "cfgs[1].inner.tagged.p0=0",
    "pairs[0].1.tag=0",
    "pairs[0].1.p0=0",
    "pairs[1].1.tag=1",
];

const VALUES: [&str; 5] = [
    "cfgs[1].tagged.p0=5",
    "pts[1].x=3",
    "pairs[1].0=7",
    "cfgs[0].n=9",
    "pts[0].w=77",
];

const DECLS: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct Cfg { n: u32, mode: Mode, tagged: Tagged }
struct Pt { x: u32, b: bool }
cfgs: [Cfg; 2]
pts: [Pt; 2]
pairs: [(u32, Tagged); 2]
i: u32
out: u32
";

const N: usize = 0;
const MODE: usize = 2;
const TAG: usize = 4;
const P0: usize = 6;
const X: usize = 8;
const B: usize = 10;
const PAIR_TAG: usize = 14;
const PAIR_P0: usize = 16;
const MEMORY: usize = 18;

fn store(ran: &Ran) -> String {
    ran.out.trim().trim_matches(['[', ']']).replace(' ', "")
}

fn words(source: &str, i: u32, memory: &[(usize, u32)]) -> Vec<u32> {
    let vars = recant_syntax::parse_checked(source).unwrap().vars.len();
    let mut words = vec![0; vars + MEMORY];
    words[0] = i;
    for &(at, value) in memory {
        words[vars + at] = value;
    }
    words
}

fn stops(tag: &str, source: &str, start: &[u32], backward: bool) {
    raw_engines(source, start, backward, &Outcome::Stop("SAssert".into()));
    asserts(tag, source, start, backward);
}

fn asserts(tag: &str, source: &str, start: &[u32], backward: bool) {
    let file = Temp::with(&format!("indexed-field-{tag}.rc"), source);
    let path = file.path().to_str().unwrap();
    let csv = crate::support::csv(start);
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut args = vec!["run", path, "--engine", engine, "--store", &csv];
            args.extend(
                (engine == "mir")
                    .then_some(["--fuel", "4096", "--budget", "4096"])
                    .into_iter()
                    .flatten(),
            );
            args.extend(backward.then_some("--backward"));
            args.extend(opt.then_some("--opt"));
            let ran = recant(&args);
            assert_eq!(ran.code, Exit::Stop, "{tag} {engine} {opt}: {ran:?}");
            assert_eq!(
                ran.out.trim(),
                "stop SAssert",
                "{tag} {engine} {opt}: {ran:?}"
            );
        }
    }
}

fn passes(source: &str, start: &[u32], end: &[u32]) {
    raw_engines(source, start, false, &Outcome::Ok(end.to_vec()));
    raw_engines(source, end, true, &Outcome::Ok(start.to_vec()));
}

fn checked(tag: &str, source: &str) -> Ran {
    let file = Temp::with(&format!("indexed-field-{tag}.rc"), source);
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn indexed_field_match_retag_check_test_and_fuzz_pass_on_every_engine() {
    let plain = Temp::with("indexed-field-showcase.rc", SHOWCASE);
    let path = plain.path().to_str().unwrap();
    let checked = recant(&["check", path]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let mut forward = vec!["run", path, "--fuel", "100000", "--budget", "100000"];
    for pin in TAGS.iter().chain(&VALUES) {
        forward.extend(["--set", pin]);
    }
    let ran = recant(&forward);
    assert_eq!(ran.code, Exit::Ok, "{ran:?}");
    let end = store(&ran);
    assert!(end.starts_with("1,4370,2849,"), "{end}");
    let limits = ["--fuel", "100000", "--budget", "100000"];
    let mut starts = Vec::new();
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut backward = vec!["run", path, "--engine", engine, "--store", &end];
            backward.extend((engine == "mir").then_some(limits).into_iter().flatten());
            backward.push("--backward");
            backward.extend(opt.then_some("--opt"));
            let ran = recant(&backward);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            let start = store(&ran);
            assert!(start.starts_with("1,0,0,"), "{engine} {opt}: {start}");
            let mut again = vec!["run", path, "--engine", engine, "--store", &start];
            again.extend((engine == "mir").then_some(limits).into_iter().flatten());
            again.extend(opt.then_some("--opt"));
            let ran = recant(&again);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            assert_eq!(store(&ran), end, "{engine} {opt}");
            starts.push(start);
        }
    }
    assert!(starts.iter().all(|s| s == &starts[0]), "{starts:?}");
    let vector = Temp::with(
        "indexed-field-vector.rc",
        &format!(
            "{SHOWCASE}// run: [{}] -> [{}] with fuel 100000 with budget 100000\n",
            starts[0].replace(',', ", "),
            end.replace(',', ", ")
        ),
    );
    let path = vector.path().to_str().unwrap();
    for args in [
        vec!["test", path, "--engine", "mir"],
        vec!["test", path, "--engine", "emu"],
        vec!["test", path, "--engine", "both"],
        vec!["test", path, "--engine", "both", "--opt"],
    ] {
        let tested = recant(&args);
        assert_eq!(tested.code, Exit::Ok, "{args:?}: {tested:?}");
        assert!(tested.out.contains("1/1 vectors"), "{args:?}: {tested:?}");
    }
    for opt in [false, true] {
        let mut args = vec!["fuzz", path];
        for pin in TAGS {
            args.extend(["--set", pin]);
        }
        args.extend(opt.then_some("--opt"));
        let fuzzed = recant(&args);
        assert_eq!(fuzzed.code, Exit::Ok, "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.starts_with("PASS "), "{opt}: {fuzzed:?}");
        assert!(fuzzed.out.contains("checked=256"), "{opt}: {fuzzed:?}");
    }
    let unpinned = recant(&["fuzz", path, "--set", "i=1", "--set", "cfgs[1].mode.tag=1"]);
    assert_eq!(unpinned.code, Exit::Diagnostics, "{unpinned:?}");
    let report = format!("{}{}", unpinned.out, unpinned.err);
    assert!(report.contains("SAssert"), "{report}");
}

#[test]
fn indexed_field_retag_stops_leave_state_untouched() {
    let source =
        format!("{DECLS}fn main() {{ retag cfgs[i].tagged : Tagged::Off -> Tagged::On }}\n");
    let around = [
        (N, 11),
        (N + 1, 12),
        (MODE + 1, 1),
        (TAG, 1),
        (P0, 13),
        (X + 1, 4),
    ];
    let start = words(&source, 1, &around);
    let mut end = start.clone();
    let tag = end.len() - MEMORY + TAG + 1;
    end[tag] = 1;
    passes(&source, &start, &end);
    stops("retag-tag", &source, &end, false);
    stops("retag-tag-back", &source, &start, true);
    for backward in [false, true] {
        let mut dirty = if backward { end.clone() } else { start.clone() };
        dirty[tag + 2] = 1;
        stops("retag-payload", &source, &dirty, backward);
        let mut invalid = start.clone();
        invalid[tag] = 2;
        stops("retag-invalid", &source, &invalid, backward);
        let mut outside = start.clone();
        outside[0] = 2;
        stops("retag-bounds", &source, &outside, backward);
    }
    let unit = format!("{DECLS}fn main() {{ retag cfgs[i].mode : Mode::A -> Mode::B }}\n");
    let start = words(&unit, 0, &[(MODE + 1, 1), (TAG, 1), (P0, 9)]);
    let mut end = start.clone();
    let mode = end.len() - MEMORY + MODE;
    end[mode] = 1;
    passes(&unit, &start, &end);
    stops("retag-unit", &unit, &end, false);
    stops("retag-unit-back", &unit, &start, true);
    let tuple = format!("{DECLS}fn main() {{ retag pairs[i].1 : Tagged::Off -> Tagged::On }}\n");
    let start = words(&tuple, 1, &[(PAIR_TAG, 1), (PAIR_P0, 6)]);
    let mut end = start.clone();
    let tag = end.len() - MEMORY + PAIR_TAG + 1;
    end[tag] = 1;
    passes(&tuple, &start, &end);
    stops("retag-tuple", &tuple, &end, false);
    let mut dirty = start.clone();
    dirty[tag + 2] = 3;
    stops("retag-tuple-payload", &tuple, &dirty, false);
}

#[test]
fn indexed_field_match_stops_on_bad_tags_and_keeps_state_on_bad_indices() {
    let arms = "Tagged::On(v) => { v += 5 }, Tagged::Off => { out += 1 }";
    let tagged = format!("{DECLS}fn main() {{ match cfgs[i].tagged {{ {arms} }} }}\n");
    let start = words(&tagged, 1, &[(TAG + 1, 1), (P0 + 1, 3), (N + 1, 8)]);
    let mut end = start.clone();
    let payload = end.len() - MEMORY + P0 + 1;
    end[payload] = 8;
    passes(&tagged, &start, &end);
    let off = words(&tagged, 0, &[(TAG + 1, 1), (P0, 4)]);
    let mut counted = off.clone();
    counted[1] = 1;
    passes(&tagged, &off, &counted);
    for backward in [false, true] {
        asserts(
            "match-tag",
            &tagged,
            &words(&tagged, 1, &[(TAG + 1, 2)]),
            backward,
        );
        stops(
            "match-bounds",
            &tagged,
            &words(&tagged, 2, &[(TAG + 1, 1)]),
            backward,
        );
    }
    let tuple = format!("{DECLS}fn main() {{ match pairs[i].1 {{ {arms} }} }}\n");
    let start = words(&tuple, 1, &[(PAIR_TAG + 1, 1), (PAIR_P0, 8)]);
    let mut end = start.clone();
    let payload = end.len() - MEMORY + PAIR_P0 + 1;
    end[payload] = 5;
    passes(&tuple, &start, &end);
    for backward in [false, true] {
        asserts(
            "match-tuple",
            &tuple,
            &words(&tuple, 1, &[(PAIR_TAG + 1, 3)]),
            backward,
        );
        stops(
            "match-tuple-bounds",
            &tuple,
            &words(&tuple, 9, &[]),
            backward,
        );
    }
    let scalar = format!(
        "{DECLS}fn main() {{ match pts[i].b {{ true => {{ out += 1 }}, false => {{ out += 2 }} }} }}\n"
    );
    let start = words(&scalar, 1, &[(B + 1, 1), (X, 6)]);
    let mut end = start.clone();
    end[1] = 1;
    passes(&scalar, &start, &end);
    for backward in [false, true] {
        asserts(
            "match-scalar",
            &scalar,
            &words(&scalar, 1, &[(B + 1, 2)]),
            backward,
        );
        stops(
            "match-scalar-bounds",
            &scalar,
            &words(&scalar, 2, &[]),
            backward,
        );
    }
}

#[test]
fn indexed_field_match_retag_check_reports_clean_diagnostics() {
    let extra = "struct Inner { x: u32 }
struct Deep { inner: Inner, tagged: Tagged }
struct Sec { secret mode: Mode, n: u32 }
deeps: [Deep; 2]
secs: [Sec; 2]
secret hidden: [Cfg; 2]
fn bump(v: &mut u32) { v += 1 }
fn ro_match(cs: &[Cfg; 2], k: &u32) { match cs[k].tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} } }
fn ro_let(cs: &[Cfg; 2], k: &u32) { if let Tagged::On(v) = cs[k].tagged { cant bump(&mut v) } }
fn ro_retag(cs: &[Cfg; 2], k: &u32) { retag cs[k].mode : Mode::A -> Mode::B }
";
    let with = "with { let cs: [Cfg; 2] = cfgs } do {";
    for (body, code, says) in [
        ("match deeps[i].inner { Mode::A => {}, Mode::B => {} }".to_string(), "R-WF-030", "match requires an enum element"),
        ("retag deeps[i].inner : Mode::A -> Mode::B".to_string(), "R-WF-030", "retag requires an enum variable"),
        ("retag pts[i].x : Mode::A -> Mode::B".to_string(), "R-WF-030", "retag requires an enum element"),
        ("retag pairs[i].0 : Mode::A -> Mode::B".to_string(), "R-WF-030", "retag requires an enum element"),
        ("match secs[i].mode { Mode::A => {}, Mode::B => {} }".to_string(), "R-SEC-001", "reads secret `secs.mode.tag`"),
        ("if let Tagged::On(v) = hidden[i].tagged { out += 1 }".to_string(), "R-SEC-001", "reads secret `hidden.tagged.tag`"),
        ("retag secs[i].mode : Mode::A -> Mode::B".to_string(), "R-SEC-001", "reads secret `secs.mode.tag`"),
        ("retag hidden[i].tagged : Tagged::Off -> Tagged::On".to_string(), "R-SEC-001", "reads secret `hidden.tagged.tag`"),
        ("cant ro_match(&cfgs, &i)".to_string(), "R-CHG-009", "cannot write a pattern payload through a shared array borrow"),
        ("cant ro_let(&cfgs, &i)".to_string(), "R-CHG-009", "cannot write a pattern payload through a shared array borrow"),
        ("cant ro_retag(&cfgs, &i)".to_string(), "R-CHG-009", "shared array borrow"),
        ("match cfgs[i].tagged { Tagged::On(v) => { i += 1 }, Tagged::Off => {} }".to_string(), "R-WF-004", "must not change its array index"),
        ("match pts[i].x { 0 => { i += 1 }, _ => {} }".to_string(), "R-WF-004", "writes an array or index read by its expression"),
        ("match pts[i].x { 0 => { pts[0].x += 1 }, _ => {} }".to_string(), "R-WF-004", "writes an array or index read by its expression"),
        ("match cfgs[i].tagged { Tagged::On(v) => { cfgs[0].n += v }, Tagged::Off => {} }".to_string(), "R-CHG-010", "must not access the matched array"),
        ("match cfgs[i].mode { Mode::A => { retag cfgs[i].mode : Mode::A -> Mode::B }, Mode::B => {} }".to_string(), "R-CHG-010", "must not access the matched array"),
        (format!("{with} match cs[i].tagged {{ Tagged::On(v) => {{ v += 1 }}, Tagged::Off => {{}} }} }}"), "R-WF-028", "writes local `cs.tagged.p0`"),
        (format!("{with} if let Tagged::On(v) = cs[i].tagged {{ cant bump(&mut v) }} }}"), "R-WF-028", "writes local `cs.tagged.p0`"),
        (format!("{with} retag cs[i].tagged : Tagged::Off -> Tagged::On }}"), "R-WF-028", "writes local `cs.tagged.tag`"),
        (format!("{with} retag cs[i].mode : Mode::A -> Mode::B }}"), "R-WF-028", "writes local `cs.mode.tag`"),
    ] {
        let ran = checked("bad", &format!("{DECLS}{extra}fn main() {{ {body} }}\n"));
        assert_eq!(ran.code, Exit::Diagnostics, "{body}: {ran:?}");
        let report = format!("{}{}", ran.out, ran.err);
        assert!(report.contains(code), "{body}: {report}");
        assert!(report.contains(says), "{body}: {report}");
        assert!(!report.contains('$') && !report.contains("__"), "{body}: {report}");
    }
}

#[test]
fn indexed_field_match_retag_check_imported_types() {
    let library = Temp::with(
        "indexed-field-lib.rc",
        "edition \"2027\"\nenum Mode { A, B }\nenum Tagged { Off, On(u32) }\nstruct Cfg { mode: Mode, tagged: Tagged, n: u32 }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let head = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\ncfgs: [lib::Cfg; 2]\ni: u32\nout: u32\n"
    );
    let good = format!(
        "{head}fn flip(cs: &mut [lib::Cfg; 2], k: &u32) {{ retag cs[k].tagged : lib::Tagged::Off -> lib::Tagged::On }}\nfn main() {{\n  match cfgs[i].mode {{ lib::Mode::A => {{ out += 1 }}, lib::Mode::B => {{ out += 2 }} }}\n  if let lib::Tagged::On(v) = cfgs[i].tagged {{ v += 1 }}\n  retag cfgs[i].mode : lib::Mode::A -> lib::Mode::B\n  match cfgs[i].n {{ 0 => {{ out += 4 }}, _ => {{}} }}\n  cant flip(&mut cfgs, &i)\n}}\n"
    );
    let ran = checked("import", &good);
    assert_eq!(ran.code, Exit::Ok, "{ran:?}");
    let bad =
        format!("{head}fn main() {{ match cfgs[i].mode {{ lib::Mode::A => {{ out += 1 }} }} }}\n");
    let ran = checked("import-missing", &bad);
    assert_eq!(ran.code, Exit::Diagnostics, "{ran:?}");
    let report = format!("{}{}", ran.out, ran.err);
    assert!(report.contains("match is missing variants B"), "{report}");
}

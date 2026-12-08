//! Named, typed `// run: { PATH = VALUE, ... } -> { ... }` vectors (#1406)
//! through the real binary: `recant test`, `fuzz`, `check` and `lint`.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;

const SHAPES: &str = "edition \"2027\"
struct Point { x: i32, y: i32 }
struct Inner { y: u16 }
struct Outer { a: u8, inner: Inner }
x: u32
n8: u8
s8: i8
n16: u16
s16: i16
neg: i32
flag: bool
wide: u64
swide: i64
p: Point
s: Outer
t: (u32, i64)
a: [u32; 3]
grid: [[u32; 3]; 2]
wa: [u64; 2]
ia: [i64; 2]
pts: [Point; 2]
fn main() { x += 1; a[0] += 1; grid[1][2] += 1; wa[1] += 1; pts[1].x += 1; wide += 1; t.1 += 1; p.y -= 1 }
";

const START: &str = "x = 5, n8 = 255, s8 = -128, n16 = 0xffff, s16 = -2, neg = -42, flag = true, \
wide = 0xffffffff, swide = -3, p.x = 3, p.y = -4, s.a = 7, s.inner.y = 9, t.0 = 1, t.1 = -5, \
a[2] = 7, grid[1][2] = 5, wa[1] = 0x100000002, ia[0] = -9, pts[0].y = -1";

const END: &str = "x = 6, n8 = 255, s8 = -128, n16 = 0xffff, s16 = -2, neg = -42, flag = true, \
wide = 0x100000000, swide = -3, p.x = 3, p.y = -5, s.a = 7, s.inner.y = 9, t.0 = 1, t.1 = -4, \
a[0] = 1, a[2] = 7, grid[1][2] = 6, wa[1] = 0x100000003, ia[0] = -9, pts[0].y = -1, pts[1].x = 1";

const ZERO_END: &str =
    "x = 1, a[0] = 1, grid[1][2] = 1, wa[1] = 1, pts[1].x = 1, wide = 1, t.1 = 1, p.y = -1";

const PAIR: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() { assert(x < 100)\n y += x }\n";

const STREAM: &str = "x y\nprocedure main\n  in_exch x;\n  x += 2;\n  out_commit x;\n  in_exch y\n";

fn shapes() -> String {
    format!(
        "{SHAPES}// run: {{ {START} }} -> {{ {END} }}\n// run: {{}} -> {{ {ZERO_END} }} with fuel 8 with budget 16\n"
    )
}

fn test(file: &Temp, extra: &[&str]) -> Ran {
    let mut args = vec!["test", file.path().to_str().unwrap()];
    args.extend_from_slice(extra);
    recant(&args)
}

fn passes(file: &Temp, extra: &[&str], vectors: usize) -> String {
    let r = test(file, extra);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out
            .contains(&format!("{vectors}/{vectors} vectors passed")),
        "{r:?}"
    );
    r.out
}

fn fails(src: &str, line: &str) -> String {
    let file = Temp::with("named-run-bad.rc", &format!("{src}// run: {line}\n"));
    let r = test(&file, &[]);
    assert_eq!(r.code, Exit::Diagnostics, "{line}: {r:?}");
    r.out
}

#[test]
fn every_scalar_width_and_shape_runs_on_both_engines_optimized() {
    let file = Temp::with("named-run-shapes.rc", &shapes());
    passes(&file, &["--engine", "both", "--opt"], 2);
    passes(&file, &["--engine", "emu"], 2);
    passes(&file, &["--prove"], 2);
}

#[test]
fn mixed_sides_stops_and_assert_parse_and_run() {
    let src = format!(
        "{PAIR}// run: {{ x = 3 }} -> [3, 3]\n// run: [3, 0] -> {{ x = 3, y = 3 }}\n// run: {{ x = 200 }} -> stop SAssert\n// run: {{}} -> {{}}\n"
    );
    let file = Temp::with("named-run-mixed.rc", &src);
    passes(&file, &["--engine", "both", "--opt"], 4);
}

#[test]
fn streams_and_horizon_take_named_stores() {
    let src = format!(
        "{STREAM}// run: {{}} in [7, 13] -> {{ x = 9, y = 13 }} out [9] with horizon\n// run: {{ }} in [7] -> stop SIn out [9]\n// run: {{ x = 5 }} in [7] -> stop SNull\n"
    );
    let file = Temp::with("named-run-stream.rc", &src);
    passes(&file, &["--engine", "both", "--opt"], 3);
}

#[test]
fn list_and_every_report_format_accept_named_vectors() {
    let file = Temp::with("named-run-formats.rc", &shapes());
    let list = test(&file, &["--list"]);
    assert_eq!(list.code, Exit::Ok, "{list:?}");
    assert!(list.out.contains("2 vectors"), "{list:?}");
    let list = test(&file, &["--list", "--format", "json"]);
    assert!(
        list.out.contains("\"vectors\":2,\"error\":null"),
        "{list:?}"
    );
    let json = test(&file, &["--format", "json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    assert!(json.out.contains("\"vectors_passed\":2"), "{json:?}");
    let sarif = test(&file, &["--format", "sarif"]);
    assert_eq!(sarif.code, Exit::Ok, "{sarif:?}");
    assert!(sarif.out.contains("\"results\":[]"), "{sarif:?}");
    let junit = test(&file, &["--format", "junit"]);
    assert_eq!(junit.code, Exit::Ok, "{junit:?}");
    assert!(junit.out.contains("failures=\"0\""), "{junit:?}");
}

#[test]
fn a_named_mismatch_prints_decoded_stores() {
    let wrong = END.replace("p.y = -5", "p.y = -6");
    let src = format!("{SHAPES}// run: {{ {START} }} -> {{ {wrong} }}\n");
    let file = Temp::with("named-run-diff.rc", &src);
    let r = test(&file, &["--engine", "both"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    for engine in ["mir forward", "emu forward"] {
        assert!(r.out.contains(engine), "{r:?}");
    }
    assert!(r.out.contains("want { x: 6, n8: 255, s8: -128"), "{r:?}");
    assert!(r.out.contains("p: { x: 3, y: -6 }"), "{r:?}");
    assert!(r.out.contains("got { x: 6,"), "{r:?}");
    assert!(r.out.contains("p: { x: 3, y: -5 }"), "{r:?}");
    assert!(
        r.out.contains("pts: [{ x: 0, y: -1 }, { x: 1, y: 0 }]"),
        "{r:?}"
    );
    assert!(!r.out.contains("4294967291"), "{r:?}");
    let sarif = test(&file, &["--format", "sarif"]);
    assert!(sarif.out.contains("y: -6"), "{sarif:?}");
    let flat = Temp::with(
        "named-run-flat-diff.rc",
        &format!("{PAIR}// run: [3, 0] -> [3, 4]\n"),
    );
    let r = test(&flat, &[]);
    assert!(
        r.out.contains("mir forward: want [3, 4], got [3, 3]"),
        "{r:?}"
    );
    let wrap = Temp::with(
        "named-run-wrap-diff.rc",
        "edition \"2027\"\nb: u8\nfn main() { b += 1 }\n// run: { b = 255 } -> { b = 0 }\n",
    );
    let r = test(&wrap, &["--engine", "both"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out
            .contains("mir forward: want { b: 0 } (raw [0]), got { b: 0 } (raw [256])"),
        "{r:?}"
    );
    assert!(
        r.out
            .contains("emu forward: want { b: 0 } (raw [0]), got { b: 0 } (raw [256])"),
        "{r:?}"
    );
    let short = Temp::with(
        "named-run-short-diff.rc",
        "edition \"2027\"\nx: u32\ny: u32\nfn main() { x += 1 }\n// run: { x = 1 } -> [2]\n",
    );
    let r = test(&short, &[]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out.contains(
            "mir forward: want { x: 2, y: 0 } (raw [2]), got { x: 2, y: 0 } (raw [2, 0])"
        ),
        "{r:?}"
    );
}

#[test]
fn fuzz_check_harness_and_lint_read_named_vectors() {
    let file = Temp::with("named-run-tools.rc", &shapes());
    let path = file.path().to_str().unwrap();
    let fuzz = recant(&["fuzz", path, "--iterations", "8"]);
    assert_eq!(fuzz.code, Exit::Ok, "{fuzz:?}");
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let prove = recant(&["check", path, "--prove"]);
    assert_eq!(prove.code, Exit::Ok, "{prove:?}");
    let separate_prog = Temp::with("named-run-harness.rc", PAIR);
    let prog_path = separate_prog.path().to_str().unwrap();
    let separate_vecs = Temp::with(
        "named-run-harness.vectors",
        "// run: { x = 3, } -> { x = 3, y = 3, }\n// run: {} -> {}\n",
    );
    let (id, _) = recant_cli::energy_budget::locate(prog_path);
    let budgets = Temp::with(
        "named-run-harness.budgets",
        &format!("{id} main data<=4294967295\n"),
    );
    let h = recant(&[
        "harness",
        prog_path,
        "--vectors",
        separate_vecs.path().to_str().unwrap(),
        "--budgets",
        budgets.path().to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(h.code, Exit::Ok, "{h:?}");
    assert!(
        h.out.contains("\"ok\":true") && h.out.contains("\"passed\":2"),
        "{h:?}"
    );
    let src = "edition \"2027\"\nx: u32\nfn main() {\n  local t: u32 = 0 { x += 1 } delocal t = 0\n}\n// run: { x = 4 } -> { x = 5 }\n";
    let lint = Temp::with("named-run-lint.rc", src);
    passes(&lint, &[], 1);
    let lint_path = lint.path().to_str().unwrap();
    let r = recant(&["lint", lint_path, "--rule", "LINT-011", "--fix", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("\"code\":\"LINT-011\""), "{r:?}");
    assert!(r.out.contains("\"fixed_count\":0"), "{r:?}");
    assert_eq!(std::fs::read_to_string(lint.path()).unwrap(), src);
}

#[test]
fn bad_paths_and_values_are_refused() {
    let small = "edition \"2027\"\nstruct Point { x: i32, y: i32 }\nn: u8\nx: u32\np: Point\narr: [u32; 3]\ngrid: [[u32; 2]; 2]\nfn main() { x += 1; arr[0] += 1; grid[0][0] += 1 }\n";
    for (line, want) in [
        ("{ x = 1, x = 2 } -> {}", "duplicate path `x`"),
        (
            "{ arr[01] = 1, arr[1] = 2 } -> {}",
            "duplicate path `arr[1]` (same slot as `arr[01]`)",
        ),
        ("{ nope = 1 } -> {}", "unknown variable `nope`"),
        ("{ p.z = 1 } -> {}", "unknown field `z`"),
        ("{ p = 1 } -> {}", "is a record: select one scalar field"),
        ("{ arr[3] = 1 } -> {}", "index 3 is out of bounds"),
        (
            "{ grid[1] = 1 } -> {}",
            "has 2 dimension(s) but 1 index(es)",
        ),
        ("{ n = 300 } -> {}", "300 is out of range for u8"),
        ("{ x = -1 } -> {}", "-1 is out of range for u32"),
    ] {
        let out = fails(small, line);
        assert!(out.contains(want), "{line}: {out}");
    }
    let unused_arr = "edition \"2027\"\nx: u32\narr: [u32; 3]\nfn main() { x += 1 }\n";
    let ok = Temp::with(
        "named-run-unused-ok.rc",
        &format!("{unused_arr}// run: {{ x = 1 }} -> {{ x = 2 }}\n"),
    );
    passes(&ok, &[], 1);
    let out = fails(unused_arr, "{ arr[0] = 1 } -> { arr[0] = 7, x = 1 }");
    assert!(out.contains("array has no memory"), "{out}");
    let out = fails(unused_arr, "{ x = 1 } -> { arr[0] = 7, x = 2 }");
    assert!(out.contains("array has no memory"), "{out}");
}

#[test]
fn malformed_named_lines_are_refused() {
    for (line, want) in [
        ("{ x } -> {}", "`x`: want `PATH = VALUE`"),
        ("{ x = } -> {}", "empty value"),
        ("{ = 1 } -> {}", "empty path"),
        ("{ , } -> {}", "empty entry"),
        ("{ x = 1,, } -> {}", "empty entry"),
        ("{ x = 1, , y = 2 } -> {}", "empty entry"),
        ("{ x = 1 -> {}", "unclosed `{`"),
        ("{ x = 1 } } -> {}", "unmatched `}`"),
        (
            "{ x = 1 } m [0] -> { x = 1 }",
            "cannot combine a named `{ ... }` store with `m [...]`",
        ),
        (
            "[0] m { x = 1 } -> [0]",
            "cannot combine a named `{ ... }` store with `m [...]`",
        ),
        (
            "{ x = 200 } -> stop SAssert with horizon",
            "`with horizon` on a run that stops",
        ),
        (
            "{ x = 1 } -> {} with nope",
            "unknown run option `with nope`",
        ),
        ("{ x = 1 } -> {} trailing", "unexpected \"trailing\""),
        (
            "{ x = 1 } -> {} with fuel 2 with fuel 3",
            "`with fuel` twice",
        ),
        ("{ x = 1 }", "want `START -> RESULT`"),
    ] {
        let out = fails(PAIR, line);
        assert!(out.contains(want), "{line}: {out}");
    }
}

#[test]
fn a_library_with_a_named_run_line_needs_main() {
    let lib = "edition \"2027\"\nfn helper() { }\n";
    let out = fails(lib, "{ x = 1 } -> {}");
    assert!(out.contains("a run line needs a procedure main"), "{out}");
    let file = Temp::with("named-run-lib.rc", &format!("{lib}// run: {{}} -> {{}}\n"));
    let check = recant(&["check", file.path().to_str().unwrap()]);
    assert_ne!(check.code, Exit::Internal, "{check:?}");
}

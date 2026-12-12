use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const DECIMATION_APP: &str = r#"edition "2027"

const PROTO: [u32; 9] = [3, 5, 7, 11, 13, 17, 19, 23, 29]
const CAL: [u32; 8] = [2, 4, 6, 8, 10, 12, 14, 16]
const BANK: [[u32; 7]; 5] = [[1, 2, 3, 4, 5, 6, 7], [8, 9, 10, 11, 12, 13, 14], [15, 16, 17, 18, 19, 20, 21], [22, 23, 24, 25, 26, 27, 28], [29, 30, 31, 32, 33, 34, 35]]
const fn decimate<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] {
  [x for x in a.step_by(S)]
}
const fn decimate_step_rev<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] {
  [x for x in a.step_by(S).rev()]
}
const fn decimate_rev_step<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] {
  [x for x in a.rev().step_by(S)]
}
const fn stride_weights<const N: u32, const S: u32>() -> [u32; (N - 1) / S + 1] {
  [i * 2 + 1 for i in (0..N).step_by(S)]
}
const fn decimate_grid<const R: u32, const C: u32, const SR: u32, const SC: u32>(g: [[u32; C]; R]) -> [[u32; (C - 1) / SC + 1]; (R - 1) / SR + 1] {
  [[x for x in row.step_by(SC)] for row in g.step_by(SR)]
}
const TAPS_ODD: [u32; 5] = decimate::<9, 2>(PROTO)
const TAPS_UNIT: [u32; 8] = decimate::<8, 1>(CAL)
const TAPS_FLIP: [u32; 4] = decimate_step_rev::<8, 2>(CAL)
const TAPS_TAIL: [u32; 4] = decimate_rev_step::<8, 2>(CAL)
const TAPS_ONE: [u32; 1] = decimate_rev_step::<9, 16>(PROTO)
const WEIGHTS: [u32; 5] = stride_weights::<9, 2>()
const SUB_BANK: [[u32; 3]; 3] = decimate_grid::<5, 7, 2, 3>(BANK)
const assert TAPS_ODD == [3, 7, 13, 19, 29]
const assert TAPS_UNIT == CAL
const assert TAPS_FLIP == [14, 10, 6, 2]
const assert TAPS_TAIL == [16, 12, 8, 4]
const assert TAPS_ONE == [29]
const assert WEIGHTS == [1, 5, 9, 13, 17]
const assert SUB_BANK == [[1, 4, 7], [15, 18, 21], [29, 32, 35]]
samples: [u32; 5]
out_fwd: u32
out_rev: u32
out_grid: u32
#[budget(erased_bits <= 0)]
fn main() {
  for i in 0..5 {
    out_fwd += samples[i] * TAPS_ODD[i] + WEIGHTS[i]
  }
  for i in 0..4 {
    out_rev += TAPS_TAIL[i] - TAPS_FLIP[i]
  }
  out_rev += TAPS_ONE[0] + TAPS_UNIT[0]
  for r in 0..3 {
    for c in 0..3 {
      out_grid += SUB_BANK[r][c]
    }
  }
}
// run: { samples[0] = 1, samples[1] = 2, samples[2] = 3, samples[3] = 4, samples[4] = 5 } -> { samples[0] = 1, samples[1] = 2, samples[2] = 3, samples[3] = 4, samples[4] = 5, out_fwd = 322, out_rev = 39, out_grid = 162 }
"#;

#[test]
fn decimation_application_runs_forward_and_inverse_on_mir_and_emu() {
    let file = Temp::with("const-strided-decimate.rc", DECIMATION_APP);
    let path = file.path().to_str().unwrap();

    let check = recant(&["check", path, "--zero-burn", "--json"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(check.out.trim(), "[]", "{check:?}");

    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    for leaked in [
        "const fn",
        "decimate",
        "stride_weights",
        "step_by",
        "PROTO",
        "SUB_BANK",
    ] {
        assert!(!mir.out.contains(leaked), "leaked {leaked}\n{}", mir.out);
    }

    for engine in ["mir", "emu"] {
        let fwd = recant(&[
            "run",
            path,
            "--engine",
            engine,
            "--named",
            "--set",
            "samples[0]=1",
            "--set",
            "samples[1]=2",
            "--set",
            "samples[2]=3",
            "--set",
            "samples[3]=4",
            "--set",
            "samples[4]=5",
        ]);
        assert_eq!(fwd.code, Exit::Ok, "{engine} fwd: {fwd:?}");
        assert!(fwd.out.contains("out_fwd = 322"), "{engine} fwd: {fwd:?}");
        assert!(fwd.out.contains("out_rev = 39"), "{engine} fwd: {fwd:?}");
        assert!(fwd.out.contains("out_grid = 162"), "{engine} fwd: {fwd:?}");

        let bwd = recant(&[
            "run",
            path,
            "--engine",
            engine,
            "--backward",
            "--named",
            "--set",
            "samples[0]=1",
            "--set",
            "samples[1]=2",
            "--set",
            "samples[2]=3",
            "--set",
            "samples[3]=4",
            "--set",
            "samples[4]=5",
            "--set",
            "out_fwd=322",
            "--set",
            "out_rev=39",
            "--set",
            "out_grid=162",
        ]);
        assert_eq!(bwd.code, Exit::Ok, "{engine} bwd: {bwd:?}");
        assert!(bwd.out.contains("out_fwd = 0"), "{engine} bwd: {bwd:?}");
        assert!(bwd.out.contains("out_rev = 0"), "{engine} bwd: {bwd:?}");
        assert!(bwd.out.contains("out_grid = 0"), "{engine} bwd: {bwd:?}");
        assert!(
            bwd.out.contains("samples = [1, 2, 3, 4, 5]"),
            "{engine} bwd: {bwd:?}"
        );
    }

    let both = recant(&[
        "run",
        path,
        "--engine",
        "both",
        "--named",
        "--set",
        "samples[0]=1",
        "--set",
        "samples[1]=2",
        "--set",
        "samples[2]=3",
        "--set",
        "samples[3]=4",
        "--set",
        "samples[4]=5",
    ]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert!(both.out.contains("engines: match"), "{both:?}");

    let tested = recant(&["test", path, "--engine", "both", "--opt", "--zero-burn"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    assert!(tested.out.contains("1/1 vectors passed"), "{tested:?}");

    for args in [
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn const_strided_comprehensions_cli_diagnostics() {
    for (decls, needle) in [
        (
            "const fn bad<const N: u32, const M: u32>(a: [u32; N]) -> [bool; M] { [x for x in a.step_by(2)] }",
            "mismatch",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [x for x in a.step_by(0)] }",
            "positive constant integer",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [x for x in a.step_by(k)] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn bad<const N: u32>(k: u32) -> [u32; 1] { [i for i in (k..N).step_by(2)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>() -> [u32; 1] { [i for i in (1..N).step_by(2)] }\nconst X = bad::<1>()",
            "1..=1024 elements",
        ),
        (
            "const fn bad<const N: u32>() -> [u32; 1] { [i for i in (0..=N).step_by(2)] }\nconst X = bad::<2>()",
            "length mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].repeat::<2>()] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> [bool; N] { [v for v in [u for u in bank.step_by(2)].concat(bank)] }",
            "mismatch",
        ),
        (
            "const fn other<const N: u32>(bank: [i32; N]) -> i32 { [u for u in bank.step_by(2)].zip([1, 2])[0] }",
            "scalar",
        ),
        (
            "const fn dec<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(2)] }\nconst X = dec::<5, 2>([1, 2, 3, 4, 5])",
            "length mismatch",
        ),
        (
            "const fn dec<const N: u32, const S: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [x for x in a.step_by(S)] }\nconst X = dec::<5, 0, 1>([1, 2, 3, 4, 5])",
            "positive constant integer",
        ),
        (
            "const fn dec<const N: u32>() -> u32 { [i for i in (0..N).step_by(2)].len() }\nconst X = dec::<2049>()",
            "1..=1024 elements",
        ),
        (
            "const fn dec<const N: u32>() -> u32 { [(i, i) for i in (0..N).step_by(2)][0].0 }\nconst X = dec::<1025>()",
            "1024 scalar leaves",
        ),
    ] {
        let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{ out += 1 }}\n");
        let file = Temp::with("const-strided-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{decls}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{decls}: {result:?}");
        assert!(result.err.contains(needle), "{decls}: {result:?}");
    }
}

#[test]
fn const_strided_comprehensions_imported_module_through_cli() {
    let dir = Temp::new("const-strided-import");
    std::fs::create_dir(dir.path()).unwrap();
    let lib = r#"edition "2027"

const STEP: u32 = 2
const fn decimate<const N: u32>(a: [u32; N]) -> [u32; (N + 1) / 2] {
  [x for x in a.step_by(STEP)]
}
const fn ramp<const N: u32>() -> [u32; (N + 1) / 2] {
  [i for i in (0..N).rev().step_by(STEP)]
}
"#;
    let main = r#"edition "2027"

import "lib.rc" as lib

const STEP: u32 = 10
const TAPS: [u32; 3] = lib::decimate([10, 20, 30, 40, 50])
const IDX: [u32; 3] = lib::ramp::<6>()
const assert TAPS == [10, 30, 50] && IDX == [5, 3, 1]
out: u32
#[budget(erased_bits <= 0)]
fn main() {
  for i in 0..3 {
    out += TAPS[i] + IDX[i]
  }
}
// run: { out = 0 } -> { out = 99 }
"#;
    std::fs::write(dir.path().join("lib.rc"), lib).unwrap();
    let main_path = dir.path().join("main.rc");
    std::fs::write(&main_path, main).unwrap();
    let path = main_path.to_str().unwrap();

    let check = recant(&["check", path, "--zero-burn"]);
    let tested = recant(&["test", path, "--engine", "both", "--opt", "--zero-burn"]);
    let mir = recant(&["mir", path]);
    std::fs::remove_dir_all(dir.path()).unwrap();

    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    assert!(tested.out.contains("1/1 vectors passed"), "{tested:?}");
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(!mir.out.contains("decimate"), "{}", mir.out);
}

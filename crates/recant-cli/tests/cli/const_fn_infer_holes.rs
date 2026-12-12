use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const POLYPHASE_FIR_EXPLICIT: &str = r#"edition "2027"

const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<16, 0, 3>(H)
const B: [i32; 5] = phase::<16, 1, 3>(H)
const C: [i32; 5] = phase::<16, 2, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
const assert B == [-200, 1300, 3700, 2300, 0]
const assert C == [0, 2300, 3700, 1300, -200]
x: [i32; 16]
y: i32
acc: i32
#[budget(erased_bits <= 0)]
fn accumulate() {
  for i in 0..5 {
    acc += x[15 - 3 * i] * A[i]
    acc += x[14 - 3 * i] * B[i]
    acc += x[13 - 3 * i] * C[i]
  }
  acc += x[0] * A[5]
}
#[budget(erased_bits <= 0)]
fn main() {
  cant accumulate()
  y += (acc + 16384) >>$ 15
  recant accumulate()
}
"#;

const POLYPHASE_FIR_INFERRED: &str = r#"edition "2027"

const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
const B: [i32; 5] = phase::<_, 1, 3>(H)
const C: [i32; 5] = phase::<_, 2, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
const assert B == [-200, 1300, 3700, 2300, 0]
const assert C == [0, 2300, 3700, 1300, -200]
x: [i32; 16]
y: i32
acc: i32
#[budget(erased_bits <= 0)]
fn accumulate() {
  for i in 0..5 {
    acc += x[15 - 3 * i] * A[i]
    acc += x[14 - 3 * i] * B[i]
    acc += x[13 - 3 * i] * C[i]
  }
  acc += x[0] * A[5]
}
#[budget(erased_bits <= 0)]
fn main() {
  cant accumulate()
  y += (acc + 16384) >>$ 15
  recant accumulate()
}
"#;

const POLYPHASE_FIR_BOUND_16: &str = r#"edition "2027"

const _: u32 = 16
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
const B: [i32; 5] = phase::<_, 1, 3>(H)
const C: [i32; 5] = phase::<_, 2, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
const assert B == [-200, 1300, 3700, 2300, 0]
const assert C == [0, 2300, 3700, 1300, -200]
x: [i32; 16]
y: i32
acc: i32
#[budget(erased_bits <= 0)]
fn accumulate() {
  for i in 0..5 {
    acc += x[15 - 3 * i] * A[i]
    acc += x[14 - 3 * i] * B[i]
    acc += x[13 - 3 * i] * C[i]
  }
  acc += x[0] * A[5]
}
#[budget(erased_bits <= 0)]
fn main() {
  cant accumulate()
  y += (acc + 16384) >>$ 15
  recant accumulate()
}
"#;

const FIR_COMPUTED_NESTED_MIXED: &str = r#"edition "2027"

const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn matrix_pick<const R: u32, const C: u32, const K: u32>(grid: [[i32; C]; R]) -> i32 {
  grid[R - 1][C - 1] + (K as i32)
}
const fn mixed_sum<const P: u32, const N: u32, const S: u32, const M: u32>(a: [i32; N], b: [i32; M]) -> i32 {
  a[P] + b[M - 1] + (S as i32)
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A_REV: [i32; 6] = phase::<_, 0, 3>(H.reverse())
const A_COMP: [i32; 6] = phase::<_, 0, 3>([H[i] for i in 0..16])
const B: [i32; 5] = phase::<_, 1, 3>(H)
const C: [i32; 5] = phase::<_, 2, 3>(H)
const PAIR: [[i32; 5]; 2] = [B, C]
const NESTED_OUT: i32 = matrix_pick::<_, 5, 7>(PAIR) + matrix_pick::<2, _, 3>(PAIR)
const MIXED_OUT: i32 = mixed_sum::<1, _, 3, _>(A_REV, B) + mixed_sum::<0, 6, 3, _>(A_COMP, C)
const assert A_REV == A_COMP
const assert NESTED_OUT == -390
const assert MIXED_OUT == 6
x: [i32; 16]
y: i32
acc: i32
meta: i32
#[budget(erased_bits <= 0)]
fn accumulate() {
  for i in 0..5 {
    acc += x[15 - 3 * i] * A_REV[i]
    acc += x[14 - 3 * i] * B[i]
    acc += x[13 - 3 * i] * C[i]
  }
  acc += x[0] * A_COMP[5]
}
#[budget(erased_bits <= 0)]
fn main() {
  cant accumulate()
  y += (acc + 16384) >>$ 15
  meta += NESTED_OUT + MIXED_OUT
  recant accumulate()
}
"#;

#[test]
fn polyphase_fir_inferred_matches_explicit_mir_build_and_both_engines() {
    let taps: [i32; 16] = [
        -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
    ];
    let window: [i32; 16] = [
        -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600,
        5100, 0, -5100,
    ];
    let direct_acc: i32 = (0..16).map(|k| window[15 - k] * taps[k]).sum();
    let expected_y = (direct_acc + 16384) >> 15;

    let exp_file = Temp::with("phase3-explicit.rc", POLYPHASE_FIR_EXPLICIT);
    let inf_file = Temp::with("phase3-inferred.rc", POLYPHASE_FIR_INFERRED);
    let bnd_file = Temp::with("phase3-bound16.rc", POLYPHASE_FIR_BOUND_16);
    let exp_path = exp_file.path().to_str().unwrap();
    let inf_path = inf_file.path().to_str().unwrap();
    let bnd_path = bnd_file.path().to_str().unwrap();

    for path in [exp_path, inf_path, bnd_path] {
        let check = recant(&["check", path, "--zero-burn", "--json"]);
        assert_eq!(check.code, Exit::Ok, "{path}: {check:?}");
        assert_eq!(check.out.trim(), "[]", "{path}: {check:?}");
    }

    for opt in [false, true] {
        for sub in ["mir", "build"] {
            let mut exp_args = vec![sub, exp_path];
            let mut inf_args = vec![sub, inf_path];
            let mut bnd_args = vec![sub, bnd_path];
            if opt {
                exp_args.push("--opt");
                inf_args.push("--opt");
                bnd_args.push("--opt");
            }
            let exp_out = recant(&exp_args);
            let inf_out = recant(&inf_args);
            let bnd_out = recant(&bnd_args);
            assert_eq!(exp_out.code, Exit::Ok, "{sub} opt={opt}: {exp_out:?}");
            assert_eq!(inf_out.code, Exit::Ok, "{sub} opt={opt}: {inf_out:?}");
            assert_eq!(bnd_out.code, Exit::Ok, "{sub} opt={opt}: {bnd_out:?}");
            assert_eq!(
                inf_out.out, exp_out.out,
                "{sub} opt={opt} inferred != explicit"
            );
            assert_eq!(
                bnd_out.out, exp_out.out,
                "{sub} opt={opt} bound16 != explicit"
            );
        }
    }

    let sets: Vec<String> = window
        .iter()
        .enumerate()
        .map(|(i, v)| format!("x[{i}]={v}"))
        .collect();
    for opt in [false, true] {
        for engine in ["mir", "emu"] {
            let mut fwd_args = vec!["run", inf_path, "--engine", engine, "--named"];
            if opt {
                fwd_args.push("--opt");
            }
            for s in &sets {
                fwd_args.push("--set");
                fwd_args.push(s);
            }
            let fwd = recant(&fwd_args);
            assert_eq!(fwd.code, Exit::Ok, "{engine} opt={opt} fwd: {fwd:?}");
            assert!(
                fwd.out.contains(&format!("y = {expected_y}")),
                "{engine} opt={opt} fwd: {fwd:?}"
            );
            assert!(
                fwd.out.contains("acc = 0"),
                "{engine} opt={opt} fwd: {fwd:?}"
            );

            let y_set = format!("y={expected_y}");
            let mut bwd_args = vec!["run", inf_path, "--engine", engine, "--backward", "--named"];
            if opt {
                bwd_args.push("--opt");
            }
            for s in &sets {
                bwd_args.push("--set");
                bwd_args.push(s);
            }
            bwd_args.push("--set");
            bwd_args.push(&y_set);
            let bwd = recant(&bwd_args);
            assert_eq!(bwd.code, Exit::Ok, "{engine} opt={opt} bwd: {bwd:?}");
            assert!(
                bwd.out.contains("y = 0") && bwd.out.contains("acc = 0"),
                "{engine} opt={opt} bwd: {bwd:?}"
            );
        }
    }

    for args in [
        vec!["fmt", "--check", inf_path],
        vec!["lint", inf_path, "--json"],
        vec!["doc", inf_path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn fir_computed_nested_and_mixed_positions_run_and_format() {
    let taps: [i32; 16] = [
        -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
    ];
    let window: [i32; 16] = [
        -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600,
        5100, 0, -5100,
    ];
    let direct_acc: i32 = (0..16).map(|k| window[15 - k] * taps[k]).sum();
    let expected_y = (direct_acc + 16384) >> 15;
    let file = Temp::with("fir-computed-nested-mixed.rc", FIR_COMPUTED_NESTED_MIXED);
    let path = file.path().to_str().unwrap();

    let check = recant(&["check", path, "--zero-burn", "--json"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(check.out.trim(), "[]", "{check:?}");

    let sets: Vec<String> = window
        .iter()
        .enumerate()
        .map(|(i, v)| format!("x[{i}]={v}"))
        .collect();
    for opt in [false, true] {
        for engine in ["mir", "emu"] {
            let mut fwd_args = vec!["run", path, "--engine", engine, "--named"];
            if opt {
                fwd_args.push("--opt");
            }
            for s in &sets {
                fwd_args.push("--set");
                fwd_args.push(s);
            }
            let fwd = recant(&fwd_args);
            assert_eq!(fwd.code, Exit::Ok, "{engine} opt={opt}: {fwd:?}");
            assert!(
                fwd.out.contains(&format!("y = {expected_y}"))
                    && fwd.out.contains("meta = -384")
                    && fwd.out.contains("acc = 0"),
                "{engine} opt={opt}: {fwd:?}"
            );

            let y_set = format!("y={expected_y}");
            let mut bwd_args = vec!["run", path, "--engine", engine, "--backward", "--named"];
            if opt {
                bwd_args.push("--opt");
            }
            for s in &sets {
                bwd_args.push("--set");
                bwd_args.push(s);
            }
            bwd_args.push("--set");
            bwd_args.push(&y_set);
            bwd_args.push("--set");
            bwd_args.push("meta=-384");
            let bwd = recant(&bwd_args);
            assert_eq!(bwd.code, Exit::Ok, "{engine} opt={opt} bwd: {bwd:?}");
            assert!(
                bwd.out.contains("y = 0")
                    && bwd.out.contains("meta = 0")
                    && bwd.out.contains("acc = 0"),
                "{engine} opt={opt} bwd: {bwd:?}"
            );
        }
    }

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
fn const_fn_infer_holes_cli_diagnostics() {
    let header = r#"edition "2027"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn same<const N: u32, const K: u32>(a: [i32; N], b: [i32; N]) -> i32 { a[0] + b[0] + (K as i32) }
const fn mix<const N: u32, const M: u32>(a: [i32; N], b: [i32; M]) -> i32 { a[0] + b[0] }
const fn plus1<const N: u32, const K: u32>(a: [i32; N + 1]) -> i32 { a[0] + (K as i32) }
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
"#;
    for (body, needle) in [
        (
            "const _: u32 = 15\nconst A: [i32; 6] = phase::<_, 0, 3>(H)\nout: i32\nfn main() {}",
            "length mismatch",
        ),
        (
            "const _: bool = true\nconst A: [i32; 6] = phase::<_, 0, 3>(H)\nout: i32\nfn main() {}",
            "u32",
        ),
        (
            "_: u32\nconst A: [i32; 6] = phase::<_, 0, 3>(H)\nout: i32\nfn main() {}",
            "not constant",
        ),
        (
            "out: i32\nfn helper(_: &u32, y: &mut i32) { y += phase::<_, 0, 3>(H)[0] }\nfn main() {}",
            "not constant",
        ),
        (
            "out: i32\nfn main() { with { let _: u32 = 16 } do { out += phase::<_, 0, 3>(H)[0] } }",
            "not constant",
        ),
        (
            "const fn outer<const _: u32>(bank: [i32; 16]) -> [i32; 6] { phase::<_, 0, 3>(bank) }\nout: i32\nfn main() {}",
            "mismatch",
        ),
        (
            "const A: [i32; 6] = phase::<(_), 0, 3>(H)\nout: i32\nfn main() {}",
            "not constant",
        ),
        (
            "const A: [i32; 6] = phase::<_ + 0, 0, 3>(H)\nout: i32\nfn main() {}",
            "not constant",
        ),
        (
            "const A = same::<_, 1>([1, 2], [1, 2, 3])\nout: i32\nfn main() {}",
            "conflicting",
        ),
        (
            "const A = mix::<4, _>([1, 2], [1, 2, 3])\nout: i32\nfn main() {}",
            "conflicting",
        ),
        (
            "const fn unused<const K: u32, const L: u32>(a: [i32; K], b: [i32; L]) -> i32 { same::<_, 1>(a, b) }\nout: i32\nfn main() {}",
            "conflicting",
        ),
        (
            "const A: [i32; 6] = phase::<16, _, 3>(H)\nout: i32\nfn main() {}",
            "cannot infer",
        ),
        (
            "const A: [i32; 6] = phase::<16, 0, _>(H)\nout: i32\nfn main() {}",
            "cannot infer",
        ),
        (
            "const A: i32 = plus1::<_, 0>([1, 2, 3])\nout: i32\nfn main() {}",
            "cannot infer",
        ),
        (
            "const A = H.take::<_>()\nout: i32\nfn main() {}",
            "not constant",
        ),
        (
            "x: [i32; 16]\nfn work<const N: u32, const K: u32>(a: &mut [i32; N]) { a[0] += (K as i32) }\nfn main() { cant work::<16, _>(&mut x) }",
            "cannot infer",
        ),
        (
            "x: [i32; 16]\nfn work<const N: u32, const K: u32>(a: &mut [i32; N]) { a[0] += (K as i32) }\nfn main() { cant work::<(_), 1>(&mut x) }",
            "not a declared const",
        ),
    ] {
        let source = format!("{header}{body}\n");
        let file = Temp::with("const-fn-infer-holes-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{body}: {result:?}");
        assert!(result.err.contains(needle), "{body}: {result:?}");
    }
}

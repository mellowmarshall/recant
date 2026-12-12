use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const POLYPHASE_FIR_GENERIC: &str = r#"edition "2027"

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

const POLYPHASE_FIR_FIXED: &str = r#"edition "2027"

const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = [H[i] for i in (0..16).step_by(3)]
const B: [i32; 5] = [H[i] for i in (1..16).step_by(3)]
const C: [i32; 5] = [H[i] for i in (2..16).step_by(3)]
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

const OFFSET_AND_INCLUSIVE_APP: &str = r#"edition "2027"

const fn odd_samples<const N: u32>(s: [i32; N]) -> [i32; N / 2] {
  [s[i] for i in (1..N).step_by(2)]
}
const fn inc_rev_step<const P: u32, const N: u32, const S: u32>(s: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [s[i] for i in (P..=(N - 1)).rev().step_by(S)]
}
const fn inc_step_rev<const P: u32, const N: u32, const S: u32>(s: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [s[i] for i in (P..=(N - 1)).step_by(S).rev()]
}
const fn top_u32<const P: u32, const Q: u32>() -> [u32; 2] {
  [i for i in (P..=Q).rev()]
}
const SIGNAL: [i32; 8] = [10, -20, 30, -40, 50, -60, 70, -80]
const ODD: [i32; 4] = odd_samples(SIGNAL)
const RS: [i32; 3] = inc_rev_step::<1, 8, 3>(SIGNAL)
const SR: [i32; 3] = inc_step_rev::<1, 8, 3>(SIGNAL)
const TOP: [u32; 2] = top_u32::<4294967294, 4294967295>()
const assert ODD == [-20, -40, -60, -80]
const assert RS == [-80, 50, -20]
const assert SR == [-80, 50, -20]
const assert TOP == [4294967295, 4294967294]
out_odd: i32
out_span: u32
#[budget(erased_bits <= 0)]
fn main() {
  for i in 0..4 {
    out_odd += ODD[i]
  }
  out_span += TOP[0] - TOP[1]
}
// run: { out_odd = 0, out_span = 0 } -> { out_odd = -200, out_span = 1 }
"#;

#[test]
fn polyphase_fir_generic_matches_fixed_and_direct_q15_convolution() {
    let taps: [i32; 16] = [
        -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
    ];
    let window: [i32; 16] = [
        -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600,
        5100, 0, -5100,
    ];
    let direct_acc: i32 = (0..16).map(|k| window[15 - k] * taps[k]).sum();
    let expected_y = (direct_acc + 16384) >> 15;

    let gen_file = Temp::with("phase3-generic.rc", POLYPHASE_FIR_GENERIC);
    let fix_file = Temp::with("phase3-fixed.rc", POLYPHASE_FIR_FIXED);
    let gen_path = gen_file.path().to_str().unwrap();
    let fix_path = fix_file.path().to_str().unwrap();

    let check = recant(&["check", gen_path, "--zero-burn", "--json"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(check.out.trim(), "[]", "{check:?}");

    let mir_gen = recant(&["mir", gen_path]);
    let mir_fix = recant(&["mir", fix_path]);
    assert_eq!(mir_gen.code, Exit::Ok, "{mir_gen:?}");
    assert_eq!(mir_fix.code, Exit::Ok, "{mir_fix:?}");
    assert_eq!(mir_gen.out, mir_fix.out);
    for leaked in ["const fn", "phase", "step_by"] {
        assert!(!mir_gen.out.contains(leaked), "leaked {leaked}");
    }

    let sets: Vec<String> = window
        .iter()
        .enumerate()
        .map(|(i, v)| format!("x[{i}]={v}"))
        .collect();
    for opt in [false, true] {
        for engine in ["mir", "emu"] {
            let mut fwd_args = vec!["run", gen_path, "--engine", engine, "--named"];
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
            let mut bwd_args = vec!["run", gen_path, "--engine", engine, "--backward", "--named"];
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
        vec!["fmt", "--check", gen_path],
        vec!["lint", gen_path, "--json"],
        vec!["doc", gen_path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn offset_and_inclusive_app_runs_and_formats_through_cli() {
    let file = Temp::with("const-offset-app.rc", OFFSET_AND_INCLUSIVE_APP);
    let path = file.path().to_str().unwrap();

    for opt in [false, true] {
        let mut args = vec!["test", path, "--engine", "both", "--zero-burn"];
        if opt {
            args.push("--opt");
        }
        let tested = recant(&args);
        assert_eq!(tested.code, Exit::Ok, "opt={opt}: {tested:?}");
        assert!(tested.out.contains("1/1 vectors passed"), "{tested:?}");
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
fn const_offset_comprehensions_cli_diagnostics() {
    for (decls, needle) in [
        (
            "const fn bad<const N: u32, const M: u32>() -> [u32; M] { [i for i in 0..N] }",
            "mismatch",
        ),
        (
            "const fn bad<const N: u32, const P: u32, const S: u32>(b: [i32; N]) -> [bool; (N - P + S - 1) / S] { [b[i] for i in (P..N).step_by(S)] }",
            "mismatch",
        ),
        (
            "const fn bad<const P: u32, const N: u32>(k: u32) -> [u32; 1] { [i for i in (k + P)..N] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const P: u32, const N: u32>() -> [bool; 1] { [b for b in (P == 0)..(N == 0)] }",
            "integer bounds",
        ),
        (
            "const fn bad<const N: u32>() -> [u32; 1] { [i for i in (-1)..N] }",
            "outside the scalar type range",
        ),
        (
            "const fn bad<const P: u32, const N: u32>() -> u32 { [i for i in P..=N].len() }\nconst X = bad::<4294967295, 4294967294>()",
            "1..=1024 elements",
        ),
        (
            "const fn bad<const P: u32, const N: u32>() -> u32 { [i for i in P..=N].len() }\nconst X = bad::<0, 4294967295>()",
            "1..=1024 elements",
        ),
        (
            "const fn bad<const N: u32, const P: u32, const S: u32>(b: [i32; N]) -> [i32; 6] { [b[i] for i in (P..=N).step_by(S)] }\nconst X = bad::<16, 1, 3>([0; 16])",
            "out of bounds",
        ),
        (
            "const LAST: word = 256\nconst fn bad<const START: u32>() -> [u8; 16] { [i for i in (START as u8)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst fn bad<const START: u32>() -> [u8; 16] { [i for i in (START as u8)..LAST] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst fn bad<const END: u32>() -> [u8; 2] { [i for i in FIRST..=(END as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const FIRST: word = 256\nconst fn bad<const END: u32>() -> [u8; 2] { [i for i in FIRST..(END as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const A: word = 200\nconst B: word = 56\nconst fn bad<const START: u32>() -> [u8; 2] { [i for i in (START as u8)..=(A + B)] }",
            "outside the scalar type range",
        ),
        (
            "const A: word = 200\nconst B: word = 56\nconst fn bad<const END: u32>() -> [u8; 2] { [i for i in (A + B)..=(END as u8)] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 128\nconst fn bad<const START: u32>() -> [i8; 2] { [i for i in (START as i8)..=LAST] }",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst V: [u8; 2] = [i for i in (255 as u8)..=LAST]",
            "outside the scalar type range",
        ),
        (
            "const LAST: word = 256\nconst fn bad<const START: u32>() -> u32 { let mut s: u32 = 0; for i in (START as u8)..=LAST { s += (i as u32) }; s }",
            "outside the scalar type range",
        ),
    ] {
        let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{ out += 1 }}\n");
        let file = Temp::with("const-offset-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{decls}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{decls}: {result:?}");
        assert!(result.err.contains(needle), "{decls}: {result:?}");
    }
}

const FIR_WORD_FRAME_BAD: &str = r#"edition "2027"
const LAST: word = 256
const fn positions<const START: u32>() -> [u8; 16] {
  [i for i in (START as u8)..=LAST]
}
const POS: [u8; 16] = positions::<241>()
const assert POS[15] > u8::MAX
const SIGNAL: [i32; 16] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100]
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
acc: i32
last: u32
fn main() {
  last += (POS[15] as u32)
  for j in 0..16 {
    acc += SIGNAL[j] * H[15 - j]
  }
}
"#;

const FIR_WORD_FRAME_SMALL: &str = r#"edition "2027"
const LAST: word = 255
const fn positions<const START: u32>() -> [u8; 16] {
  [i for i in (START as u8)..=LAST]
}
const POS: [u8; 16] = positions::<240>()
const assert POS[15] == 255
const SIGNAL: [i32; 16] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100]
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
acc: i32
last: u32
fn main() {
  last += (POS[15] as u32)
  for j in 0..16 {
    acc += SIGNAL[j] * H[15 - j]
  }
}
"#;

const FIR_WORD_FRAME_OK: &str = r#"edition "2027"
const LAST: word = 256
const fn positions<const START: u32>() -> [u16; 16] {
  [i for i in (START as u16)..=LAST]
}
const POS: [u16; 16] = positions::<241>()
const assert POS[15] > 255
const SIGNAL: [i32; 16] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100]
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
acc: i32
last: u32
fn main() {
  last += (POS[15] as u32)
  for j in 0..16 {
    acc += SIGNAL[j] * H[15 - j]
  }
}
"#;

#[test]
fn fir_word_frame_bounds_reject_bad_and_match_engines_on_controls() {
    let taps: [i32; 16] = [
        -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
    ];
    let signal: [i32; 16] = [
        -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600,
        5100, 0, -5100,
    ];
    let expected_acc: i32 = (0..16).map(|j| signal[j] * taps[15 - j]).sum();

    let bad = Temp::with("word-frame-bad.rc", FIR_WORD_FRAME_BAD);
    let bad_check = recant(&["check", bad.path().to_str().unwrap()]);
    assert_eq!(bad_check.code, Exit::Diagnostics, "{bad_check:?}");
    assert!(bad_check.err.contains("R-WF-017"), "{bad_check:?}");
    assert!(
        bad_check.err.contains("outside the scalar type range"),
        "{bad_check:?}"
    );

    for (name, src, expected_last) in [
        ("word-frame-small.rc", FIR_WORD_FRAME_SMALL, 255u32),
        ("word-frame-ok.rc", FIR_WORD_FRAME_OK, 256u32),
    ] {
        let file = Temp::with(name, src);
        let path = file.path().to_str().unwrap();
        let check = recant(&["check", path, "--json"]);
        assert_eq!(check.code, Exit::Ok, "{name}: {check:?}");
        assert_eq!(check.out.trim(), "[]", "{name}: {check:?}");

        for opt in [false, true] {
            for engine in ["mir", "emu"] {
                let mut fwd_args = vec!["run", path, "--engine", engine, "--named"];
                if opt {
                    fwd_args.push("--opt");
                }
                let fwd = recant(&fwd_args);
                assert_eq!(fwd.code, Exit::Ok, "{name} {engine} opt={opt}: {fwd:?}");
                assert!(
                    fwd.out.contains(&format!("acc = {expected_acc}")),
                    "{name} {engine} opt={opt}: {fwd:?}"
                );
                assert!(
                    fwd.out.contains(&format!("last = {expected_last}")),
                    "{name} {engine} opt={opt}: {fwd:?}"
                );

                let acc_set = format!("acc={expected_acc}");
                let last_set = format!("last={expected_last}");
                let mut bwd_args = vec![
                    "run",
                    path,
                    "--engine",
                    engine,
                    "--backward",
                    "--named",
                    "--set",
                    &acc_set,
                    "--set",
                    &last_set,
                ];
                if opt {
                    bwd_args.push("--opt");
                }
                let bwd = recant(&bwd_args);
                assert_eq!(bwd.code, Exit::Ok, "{name} {engine} opt={opt} bwd: {bwd:?}");
                assert!(
                    bwd.out.contains("acc = 0") && bwd.out.contains("last = 0"),
                    "{name} {engine} opt={opt} bwd: {bwd:?}"
                );
            }
        }
    }
}

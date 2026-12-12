use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SIGNAL: [i32; 64] = [
    -11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0,
    -5100, 3600, -1500, 7200, 2100, -3000, 5700, 600, -4500, 4200, -900, 7800, 2700, -2400, 6300,
    1200, 9900, 4800, -900, 7200, 1500, 9600, 3900, -1800, 6300, 600, 8700, 3000, -2700, 5400,
    -300, -6000, 2100, -3600, 4500, -1200, -6900, 1200, -4500, 3600, -2100, -7800, 300, -5400,
    2700, -3000, -8700, -600, -6300,
];

const TAPS: [i32; 16] = [
    -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
];

fn fir_program_calls(range_expr: &str, explicit_calls: bool) -> String {
    let dims = if explicit_calls { "64, 16" } else { "_, _" };
    format!(
        r#"edition "2027"

const fn fir<const K: u32>(window: [i32; K], taps: [i32; K]) -> i32 {{
  let mut acc: i32 = 0
  for j in 0..K {{
    acc += window[j] * taps[K - 1 - j]
  }}
  (acc + 16384) >>$ 15
}}
const fn channel<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {{
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in {range_expr}]
}}
const SIGNAL: [i32; 64] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100, 3600, -1500, 7200, 2100, -3000, 5700, 600, -4500, 4200, -900, 7800, 2700, -2400, 6300, 1200, 9900, 4800, -900, 7200, 1500, 9600, 3900, -1800, 6300, 600, 8700, 3000, -2700, 5400, -300, -6000, 2100, -3600, 4500, -1200, -6900, 1200, -4500, 3600, -2100, -7800, 300, -5400, 2700, -3000, -8700, -600, -6300]
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A = channel::<{dims}, 0, 3>(SIGNAL, H)
const B = channel::<{dims}, 1, 3>(SIGNAL, H)
const C = channel::<{dims}, 2, 3>(SIGNAL, H)
const assert A == [-1707, -984, -177, 757, 975, 772, 1248, 2116, 2709, 2788, 2498, 2138, 865, -407, -753, -1057, -1361]
const assert B == [-1523, -673, 177, 984, 865, 746, 1568, 2403, 2870, 2738, 2416, 1728, 371, -565, -785, -1131]
const assert C == [-1169, -362, 488, 959, 755, 973, 1931, 2649, 2795, 2539, 2295, 1360, 3, -680, -984, -1330]
y: [i32; 49]
#[budget(erased_bits <= 0)]
fn main() {{
  for i in 0..16 {{
    y[3 * i] += A[i]
    y[3 * i + 1] += B[i]
    y[3 * i + 2] += C[i]
  }}
  y[48] += A[16]
}}
"#
    )
}

fn fir_program(range_expr: &str) -> String {
    fir_program_calls(range_expr, false)
}

fn crc_program(range_expr: &str, expected: &[u16; 6]) -> String {
    let want = expected
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"edition "2027"

import "std/checksum.rc" as crc
const fn checks<const N: u32, const K: u32, const P: u32, const S: u32>(data: [u8; N]) -> [u16; (N - K + S - P) / S] {{
  let frames = data.windows::<K>()
  [crc::crc16_ccitt_slice::<_>(frames[i], K) for i in {range_expr}]
}}
const DATA: [u8; 35] = [114, 101, 99, 97, 110, 116, 44, 32, 114, 101, 99, 97, 110, 116, 44, 32, 114, 101, 99, 97, 110, 116, 58, 32, 116, 105, 110, 121, 32, 116, 101, 120, 116, 46, 10]
const SUMS = checks::<_, 8, 1, 5>(DATA)
const assert SUMS == [{want}]
out: [u16; 6]
#[budget(erased_bits <= 0)]
fn main() {{
  out ^= SUMS
}}
"#
    )
}

#[test]
fn fir_windows_length_variants_match_explicit_on_both_engines_and_restore() {
    let expected: Vec<i32> = (0..49)
        .map(|w| {
            let acc: i32 = (0..16).map(|j| SIGNAL[w + j] * TAPS[15 - j]).sum();
            (acc + 16384) >> 15
        })
        .collect();

    let exp_file = Temp::with(
        "fir-explicit.rc",
        &fir_program("(P..(N - K + 1)).step_by(S)"),
    );
    let exp_path = exp_file.path().to_str().unwrap();
    let exp_mir = recant(&["mir", exp_path]);
    assert_eq!(exp_mir.code, Exit::Ok, "{exp_mir:?}");
    let exp_raw = recant(&["build", exp_path, "--zero-burn"]);
    let exp_opt = recant(&["build", exp_path, "--zero-burn", "--opt"]);
    assert_eq!(exp_raw.code, Exit::Ok, "{exp_raw:?}");
    assert_eq!(exp_opt.code, Exit::Ok, "{exp_opt:?}");

    let variants = [
        ("fir-len.rc", "(P..len(frames)).step_by(S)", false),
        ("fir-len-explicit.rc", "(P..len(frames)).step_by(S)", true),
        ("fir-method.rc", "(P..frames.len()).step_by(S)", false),
        ("fir-inc.rc", "(P..=(len(frames) - 1)).step_by(S)", false),
        (
            "fir-recompute.rc",
            "(P..(len(x) - K + 1)).step_by(S)",
            false,
        ),
    ];
    for (name, range_expr, explicit_calls) in variants {
        let file = Temp::with(name, &fir_program_calls(range_expr, explicit_calls));
        let path = file.path().to_str().unwrap();

        let check = recant(&["check", path, "--zero-burn", "--json"]);
        assert_eq!(check.code, Exit::Ok, "{name}: {check:?}");
        assert_eq!(check.out.trim(), "[]", "{name}: {check:?}");

        let mir = recant(&["mir", path]);
        assert_eq!(mir.code, Exit::Ok, "{name}: {mir:?}");
        assert_eq!(mir.out, exp_mir.out, "{name}: R-MIR differs");

        let raw = recant(&["build", path, "--zero-burn"]);
        let opt = recant(&["build", path, "--zero-burn", "--opt"]);
        assert_eq!(raw.code, Exit::Ok, "{name}: {raw:?}");
        assert_eq!(opt.code, Exit::Ok, "{name}: {opt:?}");
        assert_eq!(raw.out, exp_raw.out, "{name}: raw PISA-T differs");
        assert_eq!(opt.out, exp_opt.out, "{name}: opt PISA-T differs");
    }

    let derived = Temp::with("fir-run.rc", &fir_program("(P..len(frames)).step_by(S)"));
    let path = derived.path().to_str().unwrap();
    let bwd_sets: Vec<String> = expected
        .iter()
        .enumerate()
        .map(|(i, v)| format!("y[{i}]={v}"))
        .collect();
    let expected_line = format!(
        "y = [{}]",
        expected
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    let zero_y = format!("y = [{}]", ["0"; 49].join(", "));
    let zero_store = format!("[{}]", ["0"; 99].join(", "));
    for opt in [false, true] {
        for engine in ["mir", "emu"] {
            let mut fwd_args = vec!["run", path, "--engine", engine, "--named"];
            if opt {
                fwd_args.push("--opt");
            }
            let fwd = recant(&fwd_args);
            assert_eq!(fwd.code, Exit::Ok, "{engine} opt={opt}: {fwd:?}");
            assert!(
                fwd.out.lines().any(|l| l == expected_line),
                "{engine} opt={opt} missing {expected_line}:\n{}",
                fwd.out
            );

            let mut bwd_args = vec!["run", path, "--engine", engine, "--backward", "--named"];
            if opt {
                bwd_args.push("--opt");
            }
            for s in &bwd_sets {
                bwd_args.push("--set");
                bwd_args.push(s);
            }
            let bwd = recant(&bwd_args);
            assert_eq!(bwd.code, Exit::Ok, "{engine} opt={opt} bwd: {bwd:?}");
            assert!(
                bwd.out.lines().any(|l| l == zero_store) && bwd.out.lines().any(|l| l == zero_y),
                "{engine} opt={opt} bwd store not restored:\n{}",
                bwd.out
            );
        }
    }

    for args in [
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let res = recant(&args);
        assert_eq!(res.code, Exit::Ok, "{args:?}: {res:?}");
    }
}

#[test]
fn crc16_windows_forward_and_both_reverse_orders_match_explicit_and_restore() {
    let forward = [28796, 47395, 37721, 55072, 14712, 47549];
    let step_rev = [47549, 14712, 55072, 37721, 47395, 28796];
    let rev_step = [34982, 65297, 57721, 44055, 52156, 38961];

    let groups: [(&str, &str, [&str; 4], [u16; 6]); 3] = [
        (
            "fwd",
            "(P..(N - K + 1)).step_by(S)",
            [
                "(P..len(frames)).step_by(S)",
                "(P..frames.len()).step_by(S)",
                "(P..=(len(frames) - 1)).step_by(S)",
                "(P..(data.len() - K + 1)).step_by(S)",
            ],
            forward,
        ),
        (
            "sr",
            "(P..(N - K + 1)).step_by(S).rev()",
            [
                "(P..len(frames)).step_by(S).rev()",
                "(P..frames.len()).step_by(S).rev()",
                "(P..=(len(frames) - 1)).step_by(S).rev()",
                "(P..(data.len() - K + 1)).step_by(S).rev()",
            ],
            step_rev,
        ),
        (
            "rs",
            "(P..(N - K + 1)).rev().step_by(S)",
            [
                "(P..len(frames)).rev().step_by(S)",
                "(P..frames.len()).rev().step_by(S)",
                "(P..=(len(frames) - 1)).rev().step_by(S)",
                "(P..(data.len() - K + 1)).rev().step_by(S)",
            ],
            rev_step,
        ),
    ];

    for (tag, explicit, variants, expected) in groups {
        let exp_file = Temp::with(
            &format!("crc-{tag}-exp.rc"),
            &crc_program(explicit, &expected),
        );
        let exp_path = exp_file.path().to_str().unwrap();
        let exp_mir = recant(&["mir", exp_path]);
        let exp_raw = recant(&["build", exp_path, "--zero-burn"]);
        let exp_opt = recant(&["build", exp_path, "--zero-burn", "--opt"]);
        assert_eq!(exp_mir.code, Exit::Ok, "{tag}: {exp_mir:?}");
        assert_eq!(exp_raw.code, Exit::Ok, "{tag}: {exp_raw:?}");
        assert_eq!(exp_opt.code, Exit::Ok, "{tag}: {exp_opt:?}");

        for (idx, variant) in variants.iter().enumerate() {
            let file = Temp::with(
                &format!("crc-{tag}-{idx}.rc"),
                &crc_program(variant, &expected),
            );
            let path = file.path().to_str().unwrap();
            let check = recant(&["check", path, "--zero-burn", "--json"]);
            assert_eq!(check.code, Exit::Ok, "{tag}-{idx}: {check:?}");
            assert_eq!(check.out.trim(), "[]", "{tag}-{idx}: {check:?}");
            assert_eq!(recant(&["mir", path]).out, exp_mir.out, "{tag}-{idx} mir");
            assert_eq!(
                recant(&["build", path, "--zero-burn"]).out,
                exp_raw.out,
                "{tag}-{idx} raw"
            );
            assert_eq!(
                recant(&["build", path, "--zero-burn", "--opt"]).out,
                exp_opt.out,
                "{tag}-{idx} opt"
            );

            if idx == 0 {
                let bwd_sets: Vec<String> = expected
                    .iter()
                    .enumerate()
                    .map(|(i, v)| format!("out[{i}]={v}"))
                    .collect();
                let expected_line = format!(
                    "out = [{}]",
                    expected
                        .iter()
                        .map(u16::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                let zero_out = "out = [0, 0, 0, 0, 0, 0]";
                let zero_store = format!("[{}]", ["0"; 12].join(", "));
                for opt in [false, true] {
                    for engine in ["mir", "emu"] {
                        let mut fwd_args = vec!["run", path, "--engine", engine, "--named"];
                        if opt {
                            fwd_args.push("--opt");
                        }
                        let fwd = recant(&fwd_args);
                        assert_eq!(fwd.code, Exit::Ok, "{tag} {engine} opt={opt}: {fwd:?}");
                        assert!(
                            fwd.out.lines().any(|l| l == expected_line),
                            "{tag} {engine} opt={opt} missing {expected_line}:\n{}",
                            fwd.out
                        );
                        let mut bwd_args =
                            vec!["run", path, "--engine", engine, "--backward", "--named"];
                        if opt {
                            bwd_args.push("--opt");
                        }
                        for s in &bwd_sets {
                            bwd_args.push("--set");
                            bwd_args.push(s);
                        }
                        let bwd = recant(&bwd_args);
                        assert_eq!(bwd.code, Exit::Ok, "{tag} {engine} opt={opt} bwd: {bwd:?}");
                        assert!(
                            bwd.out.lines().any(|l| l == zero_store)
                                && bwd.out.lines().any(|l| l == zero_out),
                            "{tag} {engine} opt={opt} bwd store not restored:\n{}",
                            bwd.out
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn const_length_comprehensions_cli_diagnostics() {
    for (decls, needle) in [
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..len(a)] }\nconst X = bad([1, 2])",
            "mismatch",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in 0..a.len()] }\nconst X = bad([1, 2])",
            "mismatch",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N], k: u32) -> [u32; 1] { [i for i in 0..(len(a) + k)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const R: u32, const C: u32>(g: [[i32; C]; R], k: u32) -> [i32; C] { [g[0][j] for j in 0..g[k].len()] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>(a: [i32; N]) -> [i32; N] { [a[i] for i in 0..(a[0] as u32)] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>(a: [i32; N]) -> [i32; N] { let hi = len(a); [a[i] for i in 0..hi] }",
            "comprehension bound must have a constant value",
        ),
        (
            "const fn bad<const N: u32>(a: [u32; N]) -> [u32; 1] { [i for i in (0..len(a)).step_by(len(a))] }",
            "step_by stride must not depend on locals",
        ),
        (
            "const fn bad<const N: u32, const K: u32>(x: [i32; N]) -> [i32; 1] { let frames = x.windows::<K>(); [frames[i][0] for i in 0..len(frames)] }\nconst X = bad::<6, 3>([1, 2, 3, 4, 5, 6])",
            "length mismatch",
        ),
    ] {
        let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
        let file = Temp::with("const-len-bad.rc", &source);
        let check = recant(&["check", file.path().to_str().unwrap(), "--json"]);
        assert_eq!(check.code, Exit::Diagnostics, "{source}\n{check:?}");
        assert!(
            check.out.contains("R-WF-017") && check.out.contains(needle),
            "{source}\n{check:?}"
        );
    }
}

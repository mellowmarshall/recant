use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const LARGE_LIMITS: [&str; 6] = [
    "--fuel",
    "200000000",
    "--budget",
    "200000000",
    "--steps",
    "250000000",
];

fn mod_pow(mut base: u64, mut exp: u64, q: u64) -> u64 {
    let mut r = 1 % q;
    base %= q;
    while exp > 0 {
        if (exp & 1) == 1 {
            r = r * base % q;
        }
        base = base * base % q;
        exp >>= 1;
    }
    r
}

fn dft(a: &[u64], q: u64, root: u64) -> Vec<u64> {
    let n = a.len() as u64;
    (0..n)
        .map(|k| {
            a.iter().enumerate().fold(0, |s, (j, &x)| {
                (s + x * mod_pow(root, (j as u64 * k) % n, q)) % q
            })
        })
        .collect()
}

fn cyclic(a: &[u64], b: &[u64], q: u64) -> Vec<u64> {
    let n = a.len();
    (0..n)
        .map(|k| (0..n).fold(0, |s, j| (s + a[j] * b[(k + n - j) % n] % q) % q))
        .collect()
}

fn words(v: &[u64]) -> Vec<u32> {
    v.iter().map(|&x| x as u32).collect()
}

fn assert_identical_compiled_programs(
    name: &str,
    explicit_src: &str,
    inferred_src: &str,
    check_opt: bool,
) {
    let exp_file = Temp::with(&format!("{name}-exp.rc"), explicit_src);
    let inf_file = Temp::with(&format!("{name}-inf.rc"), inferred_src);
    let exp_path = exp_file.path().to_str().unwrap();
    let inf_path = inf_file.path().to_str().unwrap();

    for path in [exp_path, inf_path] {
        let check = recant(&["check", path, "--zero-burn", "--json"]);
        assert_eq!(check.code, Exit::Ok, "{name} {path}: {check:?}");
        assert_eq!(check.out.trim(), "[]", "{name} {path}: {check:?}");
    }

    let opts: &[bool] = if check_opt { &[false, true] } else { &[false] };
    for &opt in opts {
        for sub in ["mir", "build"] {
            let mut exp_args = vec![sub, exp_path];
            let mut inf_args = vec![sub, inf_path];
            if opt {
                exp_args.push("--opt");
                inf_args.push("--opt");
            }
            let exp_out = recant(&exp_args);
            let inf_out = recant(&inf_args);
            assert_eq!(
                exp_out.code,
                Exit::Ok,
                "{name} {sub} opt={opt}: {exp_out:?}"
            );
            assert_eq!(
                inf_out.code,
                Exit::Ok,
                "{name} {sub} opt={opt}: {inf_out:?}"
            );
            assert_eq!(
                inf_out.out, exp_out.out,
                "{name} {sub} opt={opt}: inferred output differed from explicit"
            );
        }
    }
}

fn run_both_roundtrip(name: &str, src: &str, opt: bool, expected_lines: &[String]) {
    let file = Temp::with(&format!("{name}.rc"), src);
    let path = file.path().to_str().unwrap();
    let cost = recant(&["cost", path, "--zero-burn", "--summary"]);
    assert_eq!(cost.code, Exit::Ok, "{name} cost: {cost:?}");
    let mut args = vec![
        "run",
        path,
        "--engine",
        "both",
        "--round-trip",
        "--zero-burn",
        "--named",
    ];
    if opt {
        args.push("--opt");
    }
    args.extend(LARGE_LIMITS);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{name} opt={opt}: {result:?}");
    assert_eq!(
        result.out.matches("roundtrip: ok").count(),
        2,
        "{name} opt={opt}: {result:?}"
    );
    assert!(
        result.out.contains("engines: match"),
        "{name} opt={opt}: {result:?}"
    );
    for line in expected_lines {
        assert!(
            result.out.lines().any(|got| got == line),
            "{name} opt={opt}: missing `{line}` in:\n{}",
            result.out
        );
    }
}

#[test]
fn matrix_product_all_seven_subsets_and_row_shear_match_explicit_and_both_engines() {
    let a = [[1i32, -2, 3], [4, 5, -6]];
    let b = [[7i32, -8, 9, 1], [2, 3, -4, 5], [-6, 1, 2, -3]];
    let mut expected = [[0i32; 4]; 2];
    for r in 0..2 {
        for c in 0..4 {
            for k in 0..3 {
                expected[r][c] += a[r][k] * b[k][c];
            }
        }
    }
    let make_matmul = |args: &str| {
        format!(
            "edition \"2027\"\nimport \"std/matrix.rc\" as mat\nconst A: [[i32; 3]; 2] = {a:?}\nconst B: [[i32; 4]; 3] = {b:?}\nma: [[i32; 3]; 2]\nmb: [[i32; 4]; 3]\nout: [[i32; 4]; 2]\nchk: [[i32; 4]; 2]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  ma ^= A\n  mb ^= B\n  cant mat::matmul_acc::<{args}>(&ma, &mb, &mut out)\n  cant mat::matmul_acc::<{args}>(&ma, &mb, &mut chk)\n  recant mat::matmul_acc::<{args}>(&ma, &mb, &mut chk)\n  ma ^= A\n  mb ^= B\n}}\n"
        )
    };
    let explicit = make_matmul("2, 3, 4");
    let zeros_out = [[0i32; 4]; 2];
    let expected_lines = vec![
        format!("out = {expected:?}"),
        format!("chk = {zeros_out:?}"),
    ];
    for (idx, subset) in [
        "_, 3, 4", "2, _, 4", "2, 3, _", "_, _, 4", "_, 3, _", "2, _, _", "_, _, _",
    ]
    .into_iter()
    .enumerate()
    {
        let inferred = make_matmul(subset);
        assert_identical_compiled_programs(
            &format!("matmul-sub-{idx}"),
            &explicit,
            &inferred,
            true,
        );
        run_both_roundtrip(
            &format!("matmul-sub-{idx}"),
            &inferred,
            idx % 2 == 1,
            &expected_lines,
        );
    }

    let grid = [[10i32, -20, 30, -40], [1, 2, 3, 4], [-5, 6, -7, 8]];
    let mut sheared = grid;
    for c in 0..4 {
        sheared[0][c] += -3 * grid[2][c];
    }
    let make_shear = |args: &str| {
        format!(
            "edition \"2027\"\nimport \"std/matrix.rc\" as mat\nconst G: [[i32; 4]; 3] = {grid:?}\nmat_g: [[i32; 4]; 3]\ninv: [[i32; 4]; 3]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  mat_g ^= G\n  inv ^= G\n  with {{\n    let dst: u32 = 0\n    let src: u32 = 2\n    let scale: i32 = -3\n  }} do {{\n    cant mat::row_shear_add::<{args}>(&mut mat_g, &dst, &src, &scale)\n    cant mat::row_shear_add::<{args}>(&mut inv, &dst, &src, &scale)\n    recant mat::row_shear_add::<{args}>(&mut inv, &dst, &src, &scale)\n  }}\n  inv ^= G\n}}\n"
        )
    };
    let shear_exp = make_shear("3, 4");
    let shear_zeros = [[0i32; 4]; 3];
    for (idx, args) in ["_, 4", "3, _", "_, _"].into_iter().enumerate() {
        let inferred = make_shear(args);
        assert_identical_compiled_programs(&format!("shear-{idx}"), &shear_exp, &inferred, true);
        run_both_roundtrip(
            &format!("shear-{idx}"),
            &inferred,
            idx == 2,
            &[
                format!("mat_g = {sheared:?}"),
                format!("inv = {shear_zeros:?}"),
            ],
        );
    }
}

#[test]
fn bit_transpose_byte_transpose_and_mtf_match_explicit_and_both_engines() {
    let rows32: Vec<u32> = (0..32u32)
        .map(|i| (i.wrapping_mul(0x9E37_79B9)) ^ (1u32 << i))
        .collect();
    let mut trans32 = vec![0u32; 32];
    for (i, &row) in rows32.iter().enumerate() {
        for (j, out) in trans32.iter_mut().enumerate() {
            *out |= ((row >> j) & 1) << i;
        }
    }
    let make_bit_t = |args: &str| {
        format!(
            "edition \"2027\"\nimport \"std/permute.rc\" as perm\nconst IN: [u32; 32] = {rows32:?}\nrows: [u32; 32]\nback: [u32; 32]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  rows ^= IN\n  back ^= IN\n  cant perm::transpose_u32::<{args}>(&mut rows)\n  cant perm::transpose_u32::<{args}>(&mut back)\n  recant perm::transpose_u32::<{args}>(&mut back)\n  back ^= IN\n}}\n"
        )
    };
    let bit_exp = make_bit_t("32, 5");
    let bit_inf = make_bit_t("_, 5");
    assert_identical_compiled_programs("bit-transpose", &bit_exp, &bit_inf, true);
    run_both_roundtrip(
        "bit-transpose",
        &bit_inf,
        true,
        &[
            format!("rows = {trans32:?}"),
            format!("back = {:?}", [0u32; 32]),
        ],
    );

    let w4 = [0x0302_0100u32, 0x0706_0504, 0x0B0A_0908, 0x0F0E_0D0C];
    let w4_out = [0x0C08_0400u32, 0x0D09_0501, 0x0E0A_0602, 0x0F0B_0703];
    let make_byte_t = |args: &str| {
        format!(
            "edition \"2027\"\nimport \"std/permute.rc\" as perm\nconst W: [u32; 4] = {w4:?}\nwords: [u32; 4]\nback: [u32; 4]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  words ^= W\n  back ^= W\n  cant perm::transpose_u32::<{args}>(&mut words)\n  cant perm::transpose_u32::<{args}>(&mut back)\n  recant perm::transpose_u32::<{args}>(&mut back)\n  back ^= W\n}}\n"
        )
    };
    let byte_exp = make_byte_t("4, 2");
    let byte_inf = make_byte_t("_, 2");
    assert_identical_compiled_programs("byte-transpose", &byte_exp, &byte_inf, true);
    run_both_roundtrip(
        "byte-transpose",
        &byte_inf,
        false,
        &[
            format!("words = {w4_out:?}"),
            format!("back = {:?}", [0u32; 4]),
        ],
    );

    let make_mtf = |args: &str| {
        format!(
            "edition \"2027\"\nimport \"std/permute.rc\" as perm\nconst SRC: [u8; 6] = [98, 97, 110, 97, 110, 97]\nconst ALPHA: [u8; 3] = [97, 98, 110]\nconst REF: [u8; 6] = perm::mtf_ref::<{args}>(SRC, ALPHA)\nconst assert REF == [1, 1, 2, 1, 1, 1]\ndata: [u8; 6]\nalpha: [u8; 3]\nback: [u8; 6]\nbalpha: [u8; 3]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  data ^= SRC\n  alpha ^= ALPHA\n  back ^= SRC\n  balpha ^= ALPHA\n  cant perm::mtf_encode::<{args}>(&mut data, &mut alpha)\n  cant perm::mtf_encode::<{args}>(&mut back, &mut balpha)\n  recant perm::mtf_encode::<{args}>(&mut back, &mut balpha)\n  back ^= SRC\n  balpha ^= ALPHA\n}}\n"
        )
    };
    let mtf_exp = make_mtf("6, 3");
    for (idx, args) in ["_, 3", "6, _", "_, _"].into_iter().enumerate() {
        let inferred = make_mtf(args);
        assert_identical_compiled_programs(&format!("mtf-{idx}"), &mtf_exp, &inferred, true);
        run_both_roundtrip(
            &format!("mtf-{idx}"),
            &inferred,
            idx == 1,
            &[
                "data = [1, 1, 2, 1, 1, 1]".to_owned(),
                "alpha = [97, 110, 98]".to_owned(),
                "back = [0, 0, 0, 0, 0, 0]".to_owned(),
                "balpha = [0, 0, 0]".to_owned(),
            ],
        );
    }
}

#[test]
fn number_example_and_four_ntt_convolutions_16_to_128_match_explicit_and_both_engines() {
    assert_eq!(mod_pow(289, 64, 3329), 3328);
    assert_eq!(mod_pow(289, 128, 3329), 1);

    let x64: Vec<u64> = (0..64u64).map(|i| (i * 53 + 17) % 3329).collect();
    let y64 = dft(&x64, 3329, 56);
    let (xw64, yw64) = (words(&x64), words(&y64));
    let make_ntt64 = |n_arg: &str| {
        format!(
            "edition \"2027\"\n\nimport \"std/number.rc\" as num\n\nconst X: [u32; 64] = {xw64:?}\nconst Y: [u32; 64] = num::ntt_ref::<{n_arg}, 3329, 56>(X)\nconst assert Y == {yw64:?}\nbins: [u32; 64]\nsignal: [u32; 64]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  bins ^= X\n  signal ^= Y\n  cant num::ntt_radix2::<{n_arg}, 3329, 56>(&mut bins)\n  recant num::ntt_radix2::<{n_arg}, 3329, 56>(&mut signal)\n  signal ^= X\n}}\n"
        )
    };
    let ntt_exp = make_ntt64("64");
    let ntt_inf = make_ntt64("_");
    assert_identical_compiled_programs("ntt64-example", &ntt_exp, &ntt_inf, false);
    run_both_roundtrip(
        "ntt64-example",
        &ntt_inf,
        false,
        &[
            format!("bins = {yw64:?}"),
            format!("signal = {:?}", [0u32; 64]),
        ],
    );
    let fmt_file = Temp::with("ntt64-fmt.rc", &ntt_inf);
    let fmt_path = fmt_file.path().to_str().unwrap();
    for args in [
        vec!["fmt", "--check", fmt_path],
        vec!["lint", fmt_path, "--json"],
        vec!["doc", fmt_path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }

    for (n, q, root) in [
        (16usize, 3329u64, 630u64),
        (32, 3329, 69),
        (64, 3329, 56),
        (128, 3329, 289),
    ] {
        let a: Vec<u64> = (0..n as u64).map(|i| (i * 37 + 11) % q).collect();
        let b: Vec<u64> = (0..n as u64)
            .map(|i| if i < 8 { (i * 29 + 3) % q } else { 0 })
            .collect();
        let (fa_ref, fb_ref, conv_ref) = (dft(&a, q, root), dft(&b, q, root), cyclic(&a, &b, q));
        let (aw, bw, faw, fbw, cw) = (
            words(&a),
            words(&b),
            words(&fa_ref),
            words(&fb_ref),
            words(&conv_ref),
        );
        let make_conv = |n_arg: &str| {
            format!(
                "edition \"2027\"\nimport \"std/number.rc\" as num\nconst A: [u32; {n}] = {aw:?}\nconst B: [u32; {n}] = {bw:?}\nconst FA: [u32; {n}] = num::ntt_ref::<{n_arg}, {q}, {root}>(A)\nconst FB: [u32; {n}] = num::ntt_ref::<{n_arg}, {q}, {root}>(B)\nconst assert FA == {faw:?}\nconst assert FB == {fbw:?}\nfa: [u32; {n}]\nfb: [u32; {n}]\nfc: [u32; {n}]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  fa ^= A\n  fb ^= B\n  cant num::ntt_radix2::<{n_arg}, {q}, {root}>(&mut fa)\n  cant num::ntt_radix2::<{n_arg}, {q}, {root}>(&mut fb)\n  for i in 0..{n} {{\n    with {{\n      let x: u32 = fa[i]\n      let y: u32 = fb[i]\n      let md: u32 = {q}\n    }} do {{\n      local z: u32 = 0 {{\n        z <=> fc[i]\n        cant num::mod_mul_add(&mut z, &x, &y, &md)\n        z <=> fc[i]\n      }} delocal z = 0\n    }}\n  }}\n  fa ^= FA\n  fb ^= FB\n  recant num::ntt_radix2::<{n_arg}, {q}, {root}>(&mut fc)\n}}\n"
            )
        };
        let exp = make_conv(&n.to_string());
        let inf = make_conv("_");
        assert_identical_compiled_programs(&format!("ntt-conv-{n}"), &exp, &inf, n == 16);
        let zeros = vec![0u32; n];
        run_both_roundtrip(
            &format!("ntt-conv-{n}"),
            &inf,
            n == 16,
            &[
                format!("fa = {zeros:?}"),
                format!("fb = {zeros:?}"),
                format!("fc = {cw:?}"),
            ],
        );
    }
}

#[test]
fn forwarding_generic_struct_field_local_array_and_bound_underscore_match_explicit() {
    let x: Vec<u64> = (0..16u64).map(|i| (i * 41 + 5) % 3329).collect();
    let y = dft(&x, 3329, 630);
    let (xw, yw) = (words(&x), words(&y));
    let zeros = [0u32; 16];

    let make_combo = |outer_arg: &str, inner_arg: &str| {
        format!(
            "edition \"2027\"\nimport \"std/number.rc\" as num\nstruct Frame {{ bins: [u32; 16] }}\nconst X: [u32; 16] = {xw:?}\nconst Y: [u32; 16] = num::ntt_ref::<{inner_arg}, 3329, 630>(X)\nconst assert Y == {yw:?}\nfwd: [u32; 16]\nframe: Frame\nloc_out: [u32; 16]\n#[budget(erased_bits <= 0)]\nfn forward_ntt<const N: u32, const Q: u32, const ROOT: u32>(arr: &mut [u32; N]) {{\n  cant num::ntt_radix2::<{inner_arg}, Q, ROOT>(arr)\n}}\n#[budget(erased_bits <= 0)]\nfn main() {{\n  fwd ^= X\n  frame.bins ^= X\n  cant forward_ntt::<{outer_arg}, 3329, 630>(&mut fwd)\n  cant num::ntt_radix2::<{inner_arg}, 3329, 630>(&mut frame.bins)\n  local buf: [u32; 16] = [0; 16] {{\n    buf ^= X\n    cant num::ntt_radix2::<{inner_arg}, 3329, 630>(&mut buf)\n    loc_out ^= buf\n    recant num::ntt_radix2::<{inner_arg}, 3329, 630>(&mut buf)\n    buf ^= X\n  }} delocal buf = [0; 16]\n}}\n"
        )
    };
    let exp = make_combo("16", "16");
    let inf = make_combo("_", "_");
    assert_identical_compiled_programs("fwd-field-local", &exp, &inf, false);
    run_both_roundtrip(
        "fwd-field-local",
        &inf,
        false,
        &[
            format!("fwd = {yw:?}"),
            format!("frame = {{ bins: {yw:?} }}"),
            format!("loc_out = {yw:?}"),
        ],
    );

    let bound_local = format!(
        "edition \"2027\"\nimport \"std/number.rc\" as num\nconst _: u32 = 16\nconst X: [u32; 16] = {xw:?}\nbins: [u32; 16]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  bins ^= X\n  cant num::ntt_radix2::<_, 3329, 630>(&mut bins)\n  recant num::ntt_radix2::<_, 3329, 630>(&mut bins)\n  bins ^= X\n}}\n"
    );
    let bound_exp = bound_local
        .replace("const _: u32 = 16\n", "")
        .replace("::<_, 3329, 630>", "::<16, 3329, 630>");
    assert_identical_compiled_programs("bound-const-underscore", &bound_exp, &bound_local, true);
    run_both_roundtrip(
        "bound-const-underscore",
        &bound_local,
        false,
        &[format!("bins = {zeros:?}")],
    );
}

#[test]
fn proc_infer_holes_cli_diagnostics_and_invalid_specializations() {
    for (name, source, code, needle) in [
        (
            "missing-q",
            "edition \"2027\"\nimport \"std/number.rc\" as num\nbins: [u32; 64]\nfn main() { cant num::ntt_radix2::<64, _, 56>(&mut bins) }\n",
            "R-WF-017",
            "cannot infer const parameter `Q`",
        ),
        (
            "missing-root",
            "edition \"2027\"\nimport \"std/number.rc\" as num\nbins: [u32; 64]\nfn main() { cant num::ntt_radix2::<_, 3329, _>(&mut bins) }\n",
            "R-WF-017",
            "cannot infer const parameter `ROOT`",
        ),
        (
            "missing-stages",
            "edition \"2027\"\nimport \"std/permute.rc\" as perm\nrows: [u32; 32]\nfn main() { cant perm::transpose_u32::<32, _>(&mut rows) }\n",
            "R-WF-017",
            "cannot infer const parameter `STAGES`",
        ),
        (
            "bound-underscore-9-on-8",
            "edition \"2027\"\nimport \"std/number.rc\" as num\nconst _: u32 = 9\nbins: [u32; 8]\nfn main() { cant num::ntt_radix2::<_, 3329, 749>(&mut bins) }\n",
            "R-WF-014",
            "requires length 9, found 8",
        ),
        (
            "invalid-spec-len9-kyber8",
            "edition \"2027\"\nimport \"std/number.rc\" as num\nbins: [u32; 9]\nfn wrap<const N: u32, const K: u32>(a: &mut [u32; N]) { cant num::ntt_kyber8(a) }\nfn main() { cant wrap::<_, 1>(&mut bins) }\n",
            "R-WF-014",
            "",
        ),
        (
            "matmul-mismatch",
            "edition \"2027\"\nimport \"std/matrix.rc\" as mat\na: [[i32; 3]; 2]\nb: [[i32; 4]; 5]\nout: [[i32; 4]; 2]\nfn main() { cant mat::matmul_acc::<2, _, 4>(&a, &b, &mut out) }\n",
            "R-WF-014",
            "requires length 3, found 5",
        ),
        (
            "arity-mismatch",
            "edition \"2027\"\nimport \"std/number.rc\" as num\nbins: [u32; 64]\nfn main() { cant num::ntt_radix2::<_, 3329>(&mut bins) }\n",
            "R-WF-017",
            "expected 3 const arguments, found 2",
        ),
        (
            "older-edition",
            "edition \"2026\"\narray a[4]\nprocedure f\n  skip\nprocedure main\n  call f::<_>()\n",
            "R-SYN",
            "",
        ),
    ] {
        let file = Temp::with(&format!("proc-holes-bad-{name}.rc"), source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{name}: {result:?}");
        assert!(result.err.contains(code), "{name}: {result:?}");
        if !needle.is_empty() {
            assert!(result.err.contains(needle), "{name}: {result:?}");
        }
    }

    let len9_runtime = "edition \"2027\"\nimport \"std/number.rc\" as num\nbins: [u32; 9]\nfn main() { cant num::ntt_radix2::<_, 3329, 749>(&mut bins) }\n";
    let len9_file = Temp::with("ntt-len9-runtime.rc", len9_runtime);
    let len9_run = recant(&[
        "run",
        len9_file.path().to_str().unwrap(),
        "--engine",
        "both",
    ]);
    assert_ne!(len9_run.code, Exit::Ok, "{len9_run:?}");
    assert!(len9_run.out.contains("mir: stop SAssert"), "{len9_run:?}");
    assert!(len9_run.out.contains("emu: stop SAssert"), "{len9_run:?}");

    let dir = Temp::new("proc-holes-imported-underscore");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("u9.rc"),
        "edition \"2027\"\nconst _: u32 = 9\n",
    )
    .unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(
        &main,
        "edition \"2027\"\nimport \"u9.rc\"\nimport \"std/number.rc\" as num\nbins: [u32; 8]\nfn main() { cant num::ntt_radix2::<_, 3329, 749>(&mut bins) }\n",
    )
    .unwrap();
    let imp_bad = recant(&["check", main.to_str().unwrap()]);
    assert_eq!(imp_bad.code, Exit::Diagnostics, "{imp_bad:?}");
    assert!(imp_bad.err.contains("R-WF-014"), "{imp_bad:?}");
}

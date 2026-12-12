use super::{cyclic, dft, words};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_engine::cases_baseline::{FIR_TAPS, SIGNAL};

const LARGE_LIMITS: [&str; 6] = [
    "--fuel", "50000000", "--budget", "50000000", "--steps", "70000000",
];

fn firmware_mod(samples: &[i16], q: u64) -> Vec<u64> {
    let m = q as i64;
    samples
        .iter()
        .map(|&s| i64::from(s).rem_euclid(m) as u64)
        .collect()
}

fn check_ntt_ref_run(source: &str, expected_lines: &[String]) {
    let file = Temp::with("std-number-ntt64.rc", source);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["cost", path, "--zero-burn", "--summary"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec![
        "run",
        path,
        "--engine",
        "both",
        "--round-trip",
        "--zero-burn",
        "--named",
    ];
    args.extend(LARGE_LIMITS);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(result.out.contains("engines: match"), "{result:?}");
    for line in expected_lines {
        assert!(
            result.out.lines().any(|got| got == line),
            "missing line `{line}` in:\n{}",
            result.out
        );
    }
}

#[test]
fn stdlib_number_ntt_ref_64_matches_firmware_signal_and_both_engines() {
    let x = firmware_mod(&SIGNAL, 3329);
    let y = dft(&x, 3329, 56);
    let (xw, yw) = (words(&x), words(&y));
    let source = format!(
        "edition \"2027\"\nimport \"std/number.rc\" as num\nconst X: [u32; 64] = {xw:?}\nconst Y: [u32; 64] = num::ntt_ref::<64, 3329, 56>(X)\nconst assert Y == {yw:?}\nbins: [u32; 64]\nsignal: [u32; 64]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  bins ^= X\n  signal ^= Y\n  cant num::ntt_radix2::<64, 3329, 56>(&mut bins)\n  recant num::ntt_radix2::<64, 3329, 56>(&mut signal)\n  signal ^= X\n}}\n"
    );
    let zeros = [0u32; 64];
    check_ntt_ref_run(
        &source,
        &[format!("bins = {yw:?}"), format!("signal = {zeros:?}")],
    );
}

#[test]
fn stdlib_number_ntt_ref_64_cyclic_fir_and_edge_cases_match_references() {
    let x = firmware_mod(&SIGNAL, 3329);
    let mut h = firmware_mod(&FIR_TAPS, 3329);
    h.resize(64, 0);
    let (fx, fh, conv) = (dft(&x, 3329, 56), dft(&h, 3329, 56), cyclic(&x, &h, 3329));
    let (xw, hw, fxw, fhw, cw) = (words(&x), words(&h), words(&fx), words(&fh), words(&conv));
    let source = format!(
        "edition \"2027\"\nimport \"std/number.rc\" as num\nconst X: [u32; 64] = {xw:?}\nconst H: [u32; 64] = {hw:?}\nconst FX: [u32; 64] = num::ntt_ref::<64, 3329, 56>(X)\nconst FH: [u32; 64] = num::ntt_ref::<64, 3329, 56>(H)\nconst assert FX == {fxw:?}\nconst assert FH == {fhw:?}\nfa: [u32; 64]\nfb: [u32; 64]\nfc: [u32; 64]\n#[budget(erased_bits <= 0)]\nfn main() {{\n  fa ^= X\n  fb ^= H\n  cant num::ntt_radix2::<64, 3329, 56>(&mut fa)\n  cant num::ntt_radix2::<64, 3329, 56>(&mut fb)\n  for i in 0..64 {{\n    with {{\n      let a: u32 = fa[i]\n      let b: u32 = fb[i]\n      let md: u32 = 3329\n    }} do {{\n      local z: u32 = 0 {{\n        z <=> fc[i]\n        cant num::mod_mul_add(&mut z, &a, &b, &md)\n        z <=> fc[i]\n      }} delocal z = 0\n    }}\n  }}\n  fa ^= FX\n  fb ^= FH\n  recant num::ntt_radix2::<64, 3329, 56>(&mut fc)\n}}\n"
    );
    let zeros = [0u32; 64];
    check_ntt_ref_run(
        &source,
        &[
            format!("fa = {zeros:?}"),
            format!("fb = {zeros:?}"),
            format!("fc = {cw:?}"),
        ],
    );
    let mut checks = String::from("edition \"2027\"\nimport \"std/number.rc\" as num\n");
    for (idx, (n, q, root)) in [
        (16usize, 3329u64, 630u64),
        (32, 3329, 69),
        (64, 65537, 8224),
        (64, 998_244_353, 922_799_308),
        (6, 3329, 5),
        (4, 17, 3),
        (4, 7, 0),
        (4, 7, 10),
        (4, 1, 5),
        (8, 0x7FFF_FFFF, 123_456_789),
    ]
    .into_iter()
    .enumerate()
    {
        let input = firmware_mod(&SIGNAL[..n], q);
        let (iw, ww) = (words(&input), words(&dft(&input, q, root)));
        checks += &format!(
            "const IN_{idx}: [u32; {n}] = {iw:?}\nconst assert num::ntt_ref::<{n}, {q}, {root}>(IN_{idx}) == {ww:?}\n"
        );
    }
    checks += "#[budget(erased_bits <= 0)]\nfn main() {}\n";
    let file = Temp::with("std-number-ntt-moduli.rc", &checks);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

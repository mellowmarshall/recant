use crate::lint_uncompute::{TempDir, json, lint_l1};
use crate::support::{Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const FIR_COEFFS: &str = "const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]";

fn fir_concrete_source(body: &str) -> String {
    format!(
        "edition \"2027\"\n{FIR_COEFFS}\ny: i32\ntotal: i32\nx0: i32\nx1: i32\nx2: i32\nx3: i32\nx4: i32\nx5: i32\nx6: i32\nx7: i32\nx8: i32\nx9: i32\nx10: i32\nx11: i32\nx12: i32\nx13: i32\nx14: i32\nx15: i32\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n{body}\n}}\n#[budget(erased_bits <= 0)]\nfn sum() {{\n  cant add::<0>(&x15, &mut total)\n  cant add::<1>(&x14, &mut total)\n  cant add::<2>(&x13, &mut total)\n  cant add::<3>(&x12, &mut total)\n  cant add::<4>(&x11, &mut total)\n  cant add::<5>(&x10, &mut total)\n  cant add::<6>(&x9, &mut total)\n  cant add::<7>(&x8, &mut total)\n  cant add::<8>(&x7, &mut total)\n  cant add::<9>(&x6, &mut total)\n  cant add::<10>(&x5, &mut total)\n  cant add::<11>(&x4, &mut total)\n  cant add::<12>(&x3, &mut total)\n  cant add::<13>(&x2, &mut total)\n  cant add::<14>(&x1, &mut total)\n  cant add::<15>(&x0, &mut total)\n}}\n#[budget(erased_bits <= 0)]\nfn main() {{\n  cant sum()\n  y += (total + 16384) >>$ 15\n  recant sum()\n}}\n"
    )
}

fn fir_driver_source() -> &'static str {
    "edition \"2027\"\nimport \"./fir.rc\" as fir\ny: i32\ntotal: i32\nx0: i32\nx1: i32\nx2: i32\nx3: i32\nx4: i32\nx5: i32\nx6: i32\nx7: i32\nx8: i32\nx9: i32\nx10: i32\nx11: i32\nx12: i32\nx13: i32\nx14: i32\nx15: i32\n#[budget(erased_bits <= 0)]\nfn sum() {\n  cant fir::add::<0>(&x15, &mut total)\n  cant fir::add::<1>(&x14, &mut total)\n  cant fir::add::<2>(&x13, &mut total)\n  cant fir::add::<3>(&x12, &mut total)\n  cant fir::add::<4>(&x11, &mut total)\n  cant fir::add::<5>(&x10, &mut total)\n  cant fir::add::<6>(&x9, &mut total)\n  cant fir::add::<7>(&x8, &mut total)\n  cant fir::add::<8>(&x7, &mut total)\n  cant fir::add::<9>(&x6, &mut total)\n  cant fir::add::<10>(&x5, &mut total)\n  cant fir::add::<11>(&x4, &mut total)\n  cant fir::add::<12>(&x3, &mut total)\n  cant fir::add::<13>(&x2, &mut total)\n  cant fir::add::<14>(&x1, &mut total)\n  cant fir::add::<15>(&x0, &mut total)\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  cant sum()\n  y += (total + 16384) >>$ 15\n  recant sum()\n}\n"
}

fn mir_and_asm(dir: &Path, file: &str) -> (String, String) {
    let mir = recant_in(dir, &["mir", file]);
    assert_eq!(mir.code, Exit::Ok, "{file} mir: {mir:?}");
    let asm = recant_in(dir, &["build", file]);
    assert_eq!(asm.code, Exit::Ok, "{file} build: {asm:?}");
    (mir.out, asm.out)
}

fn store_width(mir_text: &str) -> usize {
    mir_text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("vars "))
        .map(|rest| rest.split_whitespace().count())
        .unwrap_or(0)
}

fn fir_store(width: usize, samples: &[i32; 16]) -> String {
    let mut words = vec![0u32; width];
    for (idx, &sample) in samples.iter().enumerate() {
        words[2 + idx] = sample as u32;
    }
    words
        .into_iter()
        .map(|w| w.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn verify_fir_engines(dir: &Path, file: &str, width: usize, tag: &str) {
    let vectors: [[i32; 16]; 4] = [
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32767],
        [
            1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000,
            1000, 1000,
        ],
        [
            -500, 400, -300, 200, -100, 50, 100, 250, 500, 750, 1000, 1250, 1500, 1750, 2000, 2250,
        ],
        [
            -32768, 32767, -16384, 16384, -8192, 8192, -4096, 4096, -2048, 2048, -1024, 1024, -512,
            512, -256, 256,
        ],
    ];
    for (vi, samples) in vectors.iter().enumerate() {
        let start = fir_store(width, samples);
        let mut mir_fwd = String::new();
        for engine in ["mir", "emu"] {
            let fwd = recant_in(dir, &["run", file, "--engine", engine, "--store", &start]);
            assert_eq!(fwd.code, Exit::Ok, "{tag} v{vi} {engine} fwd: {fwd:?}");
            if engine == "mir" {
                mir_fwd = fwd.out.trim().to_string();
            } else {
                assert_eq!(fwd.out.trim(), mir_fwd, "{tag} v{vi} emu!=mir");
            }
            let end = fwd
                .out
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .replace(' ', "");
            let bwd = recant_in(
                dir,
                &[
                    "run",
                    file,
                    "--engine",
                    engine,
                    "--backward",
                    "--store",
                    &end,
                ],
            );
            assert_eq!(bwd.code, Exit::Ok, "{tag} v{vi} {engine} bwd: {bwd:?}");
            let bwd_csv = bwd
                .out
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .replace(' ', "");
            assert_eq!(bwd_csv, start, "{tag} v{vi} {engine} bwd mismatch");
            let rt = recant_in(
                dir,
                &[
                    "run",
                    file,
                    "--engine",
                    engine,
                    "--round-trip",
                    "--store",
                    &start,
                ],
            );
            assert_eq!(rt.code, Exit::Ok, "{tag} v{vi} {engine} rt: {rt:?}");
            assert!(
                rt.out.contains("roundtrip: ok"),
                "{tag} v{vi} {engine} rt: {rt:?}"
            );
        }
    }
}

#[test]
fn lint_001_fir_const_table_concrete_forms_preserve_mir_asm_and_roundtrips() {
    let cases = [
        (
            "idx_k",
            "  local p: i32 = 0 {\n    p ^= sample * H[K]\n    acc += p\n    p ^= sample * H[K]\n  } delocal p = 0",
            "with { let p: i32 = sample * H[K] } do {",
        ),
        (
            "idx_0",
            "  local p: i32 = 0 {\n    p ^= sample * H[0]\n    acc += p\n    p ^= sample * H[0]\n  } delocal p = 0",
            "with { let p: i32 = sample * H[0] } do {",
        ),
        (
            "idx_k_plus_0",
            "  local p: i32 = 0 {\n    p ^= sample * H[K + 0]\n    acc += p\n    p ^= sample * H[K + 0]\n  } delocal p = 0",
            "with { let p: i32 = sample * H[K + 0] } do {",
        ),
        (
            "idx_15_minus_k",
            "  local p: i32 = 0 {\n    p ^= sample * H[15 - K]\n    acc += p\n    p ^= sample * H[15 - K]\n  } delocal p = 0",
            "with { let p: i32 = sample * H[15 - K] } do {",
        ),
        (
            "idx_k_div_2",
            "  local p: i32 = 0 {\n    p ^= sample * H[K / 2]\n    acc += p\n    p ^= sample * H[K / 2]\n  } delocal p = 0",
            "with { let p: i32 = sample * H[K / 2] } do {",
        ),
    ];

    for (tag, body, want) in cases {
        let dir = TempDir::new(&format!("lint-001-fir-{tag}"));
        let file = dir.path().join("fir.rc");
        fs::write(&file, fir_concrete_source(body)).unwrap();

        let (mir_before, asm_before) = mir_and_asm(dir.path(), "fir.rc");
        let width = store_width(&mir_before);
        assert!(width >= 18, "{tag}: {mir_before}");

        let fixed = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--fix", "--json", "fir.rc"],
        );
        assert_eq!(fixed.code, Exit::Ok, "{tag}: {fixed:?}");
        json(
            &fixed,
            "assert s['ok'] and s['fixed_count'] == 1 and len(s['lints']) == 1 and s['lints'][0]['fixed']",
        );
        let after = fs::read_to_string(&file).unwrap();
        assert!(after.contains(want), "{tag}: {after}");

        let again = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--json", "fir.rc"],
        );
        assert_eq!(again.code, Exit::Ok, "{tag}: {again:?}");
        json(&again, "assert s['ok'] and s['lints'] == []");

        let (mir_after, asm_after) = mir_and_asm(dir.path(), "fir.rc");
        assert_eq!(mir_after, mir_before, "{tag} mir drifted");
        assert_eq!(asm_after, asm_before, "{tag} asm drifted");
        verify_fir_engines(dir.path(), "fir.rc", width, tag);
    }
}

#[test]
fn lint_001_fir_isolated_library_and_imported_coeffs_preserve_mir_asm_and_engines() {
    let cases = [
        (
            "lib_k",
            None,
            format!(
                "edition \"2027\"\n{FIR_COEFFS}\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[K]\n    acc += p\n    p ^= sample * H[K]\n  }} delocal p = 0\n}}\n"
            ),
            "with { let p: i32 = sample * H[K] } do {",
            true,
        ),
        (
            "lib_0",
            None,
            format!(
                "edition \"2027\"\n{FIR_COEFFS}\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[0]\n    acc += p\n    p ^= sample * H[0]\n  }} delocal p = 0\n}}\n"
            ),
            "with { let p: i32 = sample * H[0] } do {",
            true,
        ),
        (
            "lib_k_plus_0",
            None,
            format!(
                "edition \"2027\"\n{FIR_COEFFS}\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[K + 0]\n    acc += p\n    p ^= sample * H[K + 0]\n  }} delocal p = 0\n}}\n"
            ),
            "with { let p: i32 = sample * H[K + 0] } do {",
            true,
        ),
        (
            "lib_manual_k",
            None,
            format!(
                "edition \"2027\"\n{FIR_COEFFS}\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = sample * H[K] {{\n    acc += p\n  }} delocal p = sample * H[K]\n}}\n"
            ),
            "with { let p: i32 = sample * H[K] } do {",
            false,
        ),
        (
            "lib_imported_coeffs",
            Some(format!("edition \"2027\"\n{FIR_COEFFS}\nconst ZERO: u32 = 0\n")),
            "edition \"2027\"\nimport \"./coeffs.rc\" as c\n#[budget(erased_bits <= 0)]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {\n  local p: i32 = 0 {\n    p ^= sample * c::H[K + c::ZERO]\n    acc += p\n    p ^= sample * c::H[K + c::ZERO]\n  } delocal p = 0\n}\n"
                .to_string(),
            "with { let p: i32 = sample * c::H[K + c::ZERO] } do {",
            true,
        ),
    ];

    for (tag, coeffs_src, lib_src, want, exact_mir) in cases {
        let dir = TempDir::new(&format!("lint-001-fir-lib-{tag}"));
        if let Some(coeffs) = coeffs_src {
            fs::write(dir.path().join("coeffs.rc"), coeffs).unwrap();
        }
        let lib_path = dir.path().join("fir.rc");
        fs::write(&lib_path, &lib_src).unwrap();
        fs::write(dir.path().join("main.rc"), fir_driver_source()).unwrap();

        let (mir_before, asm_before) = mir_and_asm(dir.path(), "main.rc");
        let vars_before = mir_before.lines().next().unwrap_or_default().to_string();
        let width = store_width(&mir_before);

        let fixed = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--fix", "--json", "fir.rc"],
        );
        assert_eq!(fixed.code, Exit::Ok, "{tag}: {fixed:?}");
        json(
            &fixed,
            "assert s['ok'] and s['fixed_count'] == 1 and s['lints'][0]['fixed']",
        );
        assert!(
            fs::read_to_string(&lib_path).unwrap().contains(want),
            "{tag}"
        );

        let again = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--json", "fir.rc"],
        );
        assert_eq!(again.code, Exit::Ok, "{tag}: {again:?}");
        json(&again, "assert s['ok'] and s['lints'] == []");

        let (mir_after, asm_after) = mir_and_asm(dir.path(), "main.rc");
        assert_eq!(
            mir_after.lines().next().unwrap_or_default(),
            vars_before,
            "{tag} store drifted"
        );
        if exact_mir {
            assert_eq!(mir_after, mir_before, "{tag} mir drifted");
            assert_eq!(asm_after, asm_before, "{tag} asm drifted");
        }
        let check = recant_in(dir.path(), &["check", "main.rc"]);
        assert_eq!(check.code, Exit::Ok, "{tag} check: {check:?}");
        verify_fir_engines(dir.path(), "main.rc", width, tag);
    }
}

#[test]
fn lint_001_dynamic_const_table_and_runtime_array_reads_stay_rejected() {
    let cases = [
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, step: &u32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[step]\n    acc += p\n    p ^= sample * H[step]\n  }} delocal p = 0\n}}\n"
        ),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, step: &u32, acc: &mut i32) {{\n  local p: i32 = sample * H[step] {{\n    acc += p\n  }} delocal p = sample * H[step]\n}}\n"
        ),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, step: &u32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[K + step]\n    acc += p\n    p ^= sample * H[K + step]\n  }} delocal p = 0\n}}\n"
        ),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const N: u32>(sample: &i32, acc: &mut i32) {{\n  for i in 0..N {{\n    local p: i32 = 0 {{\n      p ^= sample * H[i]\n      acc += p\n      p ^= sample * H[i]\n    }} delocal p = 0\n  }}\n}}\n"
        ),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[1 / K]\n    acc += p\n    p ^= sample * H[1 / K]\n  }} delocal p = 0\n}}\n"
        ),
        "edition \"2027\"\nconst M: [[i32; 2]; 2] = [[1, 2], [3, 4]]\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {\n  local p: i32 = 0 {\n    p ^= sample * M[K][0]\n    acc += p\n    p ^= sample * M[K][0]\n  } delocal p = 0\n}\n"
            .to_string(),
        "edition \"2027\"\nfn add<const K: u32>(src: &[i32; 16], sample: &i32, acc: &mut i32) {\n  local p: i32 = 0 {\n    p ^= sample * src[K]\n    acc += p\n    p ^= sample * src[K]\n  } delocal p = 0\n}\n"
            .to_string(),
        "edition \"2027\"\nfn add<const K: u32>(src: &[i32; 16], sample: &i32, acc: &mut i32) {\n  local p: i32 = sample * src[0] {\n    acc += p\n  } delocal p = sample * src[0]\n}\n"
            .to_string(),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &mut i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[K]\n    sample += 1\n    acc += p\n    sample -= 1\n    p ^= sample * H[K]\n  }} delocal p = 0\n}}\n"
        ),
        format!(
            "edition \"2027\"\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[K]\n    p += 1\n    acc += p\n    p -= 1\n    p ^= sample * H[K]\n  }} delocal p = 0\n}}\n"
        ),
        format!(
            "edition \"2027\"\nconst IDX: u32 = 0\n{FIR_COEFFS}\nfn add<const K: u32>(sample: &i32, acc: &mut i32) {{\n  for IDX in 0..4 {{\n    local p: i32 = 0 {{\n      p ^= sample * H[IDX]\n      acc += p\n      p ^= sample * H[IDX]\n    }} delocal p = 0\n  }}\n}}\n"
        ),
        format!(
            "edition \"2027\"\nconst IDX: u32 = 0\n{FIR_COEFFS}\nfn add<const K: u32>(IDX: &u32, sample: &i32, acc: &mut i32) {{\n  local p: i32 = 0 {{\n    p ^= sample * H[IDX]\n    acc += p\n    p ^= sample * H[IDX]\n  }} delocal p = 0\n}}\n"
        ),
    ];

    for (idx, src) in cases.iter().enumerate() {
        let file = Temp::with(&format!("lint-001-dyn-reject-{idx}.rc"), src);
        let r = lint_l1(file.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "case {idx}: {r:?}");
        assert!(r.err.is_empty(), "case {idx}: {r:?}");
        json(
            &r,
            "assert s['ok'] and s['lints'] == [] and s['fixed_count'] == 0",
        );
        assert_eq!(fs::read_to_string(file.path()).unwrap(), *src, "case {idx}");
    }
}

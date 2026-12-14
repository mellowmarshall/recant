use crate::cgen::{check_with, compile, has, interpreted, main_body, native};
use crate::support::Temp;
use std::path::Path;

#[test]
fn native_c_restores_the_memory_of_a_looping_callee_and_checks_the_words_between() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_undo_memory.rc");
    for cc in ["cc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 4, "{cc} {flags:?}");
        }
    }
    let (c, _) = compile(&file).expect("the C of a valid program");
    let main = main_body(c.path(), 'f');
    for form in [
        "static uint32_t rc_s1m[8];",
        "memcpy(rc_s1m + 0, rc_m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 0, rc_s1m + 0, (size_t)8 * sizeof *rc_m);",
        "if (v[2] == rc_s5c[0]) {",
        "if (v[3] == rc_s7c[0]) {",
        "memcpy(rc_m + 0, rc_s14m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 16, rc_s25m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 24, rc_s44m + 0, (size_t)8 * sizeof *rc_m);",
    ] {
        assert!(main.contains(form), "no `{form}` in {main}");
    }
    assert_eq!(main.matches("rc_p0_b(v);").count(), 4, "{main}");
}

#[test]
fn native_c_restores_a_large_record_in_bulk_and_reads_64_bit_flags_as_one_operation() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_wide_undo.rc");
    for cc in ["cc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 4, "{cc} {flags:?}");
        }
    }
    let (c, bin) = compile(&file).expect("the C of a valid program");
    let mut store = vec!["0"; 65];
    store[..12].copy_from_slice(&[
        "3", "10", "20", "30", "40", "50", "60", "70", "80", "0", "0", "1",
    ]);
    let store = store.join(",");
    let left = [
        "--store",
        store.as_str(),
        "--fuel",
        "128",
        "--budget",
        "128",
    ];
    assert_eq!(interpreted(&file, &left), (Some(3), "stop SAssert".into()));
    assert_eq!(
        native(bin.path(), &["--store", store.as_str()]),
        (Some(3), "stop SAssert".into())
    );
    let text = std::fs::read_to_string(c.path()).expect("read the C");
    let main = main_body(c.path(), 'f');
    for form in [
        "static uint32_t rc_s2[45];",
        "memcpy(rc_s2 + 0, v + 20, (size_t)45 * sizeof *v);",
        "memcpy(v + 20, rc_s2 + 0, (size_t)45 * sizeof *v);",
        "RC_ASSERT((v[20] | v[21] | ",
    ] {
        assert!(main.contains(form), "no `{form}` in {main}");
    }
    assert!(!main.contains("rc_p0_b(v);"), "{main}");
    for form in [
        "(v[2] ^ (uint32_t)((rc_get64(v + 1) + rc_get64(v + 3)) >> 32))",
        "(v[2] ^ (uint32_t)((rc_get64(v + 1) - rc_get64(v + 3)) >> 32))",
        "(uint32_t)(rc_shr64(rc_get64(v + 5), 3u, 0u) == (rc_get64(v + 7) + rc_w64(5u, 0u)))",
        "RC_ASSERT((v[12] | v[13] | v[14] | v[15] | v[16] | v[17] | v[18]) == 0u);",
        "const uint32_t rc_s1[1] = { v[13] };\n    { const uint64_t rc_x = rc_get64(v + 12) ^ ",
    ] {
        assert!(text.contains(form), "no `{form}` in {text}");
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_native_c_keeps_many_memory_pairs_off_the_stack() {
    let _budget = recant_meter_budgets::budget!();
    let program = |pairs: usize| {
        format!(
            "edition \"2027\"\n\nk: u32\nbig: [u32; 4096]\n\nfn f() {{\n  for i in 0..4096 {{\n    big[i] += k\n  }}\n}}\n\nfn main() {{\n{}}}\n",
            "  cant f()\n  recant f()\n".repeat(pairs)
        )
    };
    let one = Temp::with("one_pair.rc", &program(1));
    let many = Temp::with("many_pairs.rc", &program(600));
    let want = interpreted(
        one.path(),
        &[
            "--store", "1,0,0", "--fuel", "1000000", "--budget", "1000000",
        ],
    );
    assert_eq!(want.0, Some(0), "{want:?}");
    let (c, bin) = compile(many.path()).expect("it builds");
    let text = std::fs::read_to_string(c.path()).expect("read the C");
    assert_eq!(text.matches("static uint32_t rc_s").count(), 1200);
    assert_eq!(native(bin.path(), &["--store", "1,0,0"]), want);
}

#[test]
fn native_c_saves_a_pair_inside_a_fused_rotation_after_the_words_it_restores_are_written() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_rot_pair.rc");
    for cc in ["cc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 2, "{cc} {flags:?}");
        }
    }
}

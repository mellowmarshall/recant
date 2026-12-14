use crate::cgen::{check_with, compile, has, main_body};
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
        "memcpy(rc_s1m + 0, rc_m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 0, rc_s1m + 0, (size_t)8 * sizeof *rc_m);",
        "if (v[2] == rc_s5c[0]) {",
        "if (v[3] == rc_s7c[0]) {",
        "memcpy(rc_m + 0, rc_s14m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 16, rc_s25m + 0, (size_t)8 * sizeof *rc_m);",
        "memcpy(rc_m + 24, rc_s46m + 0, (size_t)8 * sizeof *rc_m);",
    ] {
        assert!(main.contains(form), "no `{form}` in {main}");
    }
    assert_eq!(main.matches("rc_p0_b(v);").count(), 4, "{main}");
}

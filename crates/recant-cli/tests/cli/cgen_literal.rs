use crate::cgen::{check_with, compile, has, main_body};
use crate::support::recant;
use recant_cli::exit::Exit;
use std::path::Path;

#[test]
fn native_c_folds_literal_expressions_and_unsigned_compares_with_zero() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_literal_forms.rc");
    let path = file.to_str().expect("utf-8 path");
    let mir = recant(&["test", path, "--engine", "mir"]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    for cc in ["gcc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 5, "{cc} {flags:?}");
        }
    }
    let (c, _) = compile(&file).expect("the C of a valid program");
    for dir in ['f', 'b'] {
        let main = main_body(c.path(), dir);
        for form in ["2u ^ 7u", "10u ^ 3u", " < 0u)"] {
            assert!(!main.contains(form), "`{form}` in {main}");
        }
        assert!(
            main.contains("(uint32_t)(rc_div(v[2], v[1]) < rc_opaque(0u))"),
            "{main}"
        );
    }
}

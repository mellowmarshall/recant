use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn example(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn ed2027_record_arrays_run_vectors_on_mir_and_pisa_t() {
    let result = recant(&[
        "test",
        &example("record_arrays.rc"),
        "--engine",
        "both",
        "--json",
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn ed2027_record_arrays_bindgen_preserves_aos_state_in_both_directions() {
    let file = example("record_arrays.rc");
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", &file, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        assert!(bindings.out.contains(if lang == "c" {
            "KernelPoint pts[2]"
        } else {
            "pub pts: [KernelPoint; 2]"
        }));
        let mut body = String::new();
        for index in [0, 1] {
            let out = if index == 0 { 44 } else { 38 };
            if lang == "rust" {
                body += &format!(
                    r#"{{
                    let mut s = KernelState::default();
                    s.index = {index}; s.out = 6; s.wide = 4294967295;
                    s.pt.x = 99; s.pt.wide = u64::MAX; s.modes[{index}].p0 = 7;
                    let before = s.clone();
                    assert_eq!(kernel_forward(&mut s), Ok(()));
                    assert_eq!(s.out, {out}); assert_eq!(s.wide, 8589934592);
                    assert_eq!(s.pts[{index}].wide, 4294967297);
                    assert_eq!(s.segs[{index}].a.y, 9); assert_eq!(s.scene.pts[{index}].x, 11);
                    assert_eq!(s.modes[{index}].tag, 1); assert_eq!(s.modes[{index}].p0, 7);
                    assert_eq!(s.pt, before.pt); assert_eq!(s.md, before.md);
                    assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);
                }}"#
                );
            } else {
                body += &format!(
                    r#"{{
                    KernelState s = {{0}};
                    s.index = {index}; s.out = 6; s.wide = UINT64_C(4294967295);
                    s.pt.x = 99; s.pt.wide = UINT64_MAX; s.modes[{index}].p0 = 7;
                    assert(kernel_forward(&s) == 0);
                    assert(s.out == {out}); assert(s.wide == UINT64_C(8589934592));
                    assert(s.pts[{index}].wide == UINT64_C(4294967297));
                    assert(s.segs[{index}].a.y == 9); assert(s.scene.pts[{index}].x == 11);
                    assert(s.modes[{index}].tag == 1); assert(s.modes[{index}].p0 == 7);
                    assert(s.pt.x == 99); assert(s.pt.wide == UINT64_MAX); assert(s.md.tag == 0);
                    assert(kernel_backward(&s) == 0);
                    assert(s.out == 6); assert(s.wide == UINT64_C(4294967295));
                    for (int j = 0; j < 2; j++) {{
                        assert(s.pts[j].x == 0 && s.pts[j].y == 0 && s.pts[j].wide == 0);
                        assert(s.segs[j].a.y == 0 && s.scene.pts[j].x == 0 && s.modes[j].tag == 0);
                    }}
                    assert(s.modes[{index}].p0 == 7);
                }}"#
                );
            }
        }
        crate::bindgen_native::compile(lang, &bindings.out, &body);
    }
}

#[test]
fn ed2027_record_arrays_document_qualified_types_and_borrowed_enums() {
    let file = example("qualified_record_arrays.rc");
    for args in [
        vec!["check", &file, "--json"],
        vec!["doc", &file, "--json"],
        vec!["doc", &file, "--format", "md"],
        vec!["doc", &file, "--format", "html"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        if args[0] == "doc" {
            assert!(result.out.contains("[a::Point; a::N]"), "{result:?}");
            assert!(result.out.contains("[a::Mode; a::N]"), "{result:?}");
        }
    }
    for lang in ["c", "rust"] {
        let result = recant(&["bindgen", &file, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        crate::bindgen_native::compile(
            lang,
            &result.out,
            if lang == "c" {
                "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 3); assert(s.wide == -1); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.wide == 0);"
            } else {
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 3); assert_eq!(s.wide, -1); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            },
        );
    }
    let source = std::fs::read_to_string(example("record_arrays.rc")).unwrap();
    let unborrowed = Temp::with(
        "record-arrays-enums.rc",
        &source
            .replace("values: &[Mode; N]", "values: [Mode; N]")
            .replace("cant inspect(&modes", "cant inspect(modes"),
    );
    let result = recant(&[
        "bindgen",
        unborrowed.path().to_str().unwrap(),
        "--lang",
        "c",
    ]);
    assert_ne!(result.code, Exit::Ok);
    assert!(
        result.err.contains("bindgen does not support tagged enums"),
        "{result:?}"
    );
}

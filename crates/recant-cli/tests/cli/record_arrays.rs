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
    for (lang, body) in [
        (
            "c",
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(kernel_backward(&s) == 0);",
        ),
        (
            "rust",
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);",
        ),
    ] {
        let path = unborrowed.path().to_str().unwrap();
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        crate::bindgen_native::compile(lang, &result.out, body);
    }
}

#[test]
fn ed2027_record_array_staged_let_and_local_reads_run_on_both_engines() {
    let staged = Temp::with(
        "record-arrays-staged.rc",
        concat!(
            "edition \"2027\"\n",
            "struct Point { x: u32, w: u64 }\n",
            "pts: [Point; 2]\n",
            "idx: u32\n",
            "out: u32\n",
            "wout: u64\n",
            "fn main() {\n",
            "  pts[0].x += 111\n",
            "  pts[1].x += 222\n",
            "  pts[0].w += 10\n",
            "  pts[1].w += 4294967297\n",
            "  with {\n",
            "    let i: u32 = idx + 1\n",
            "    let k: u32 = pts[i].x\n",
            "    let kw: u64 = pts[i].w\n",
            "  } {\n",
            "    out += k\n",
            "    wout += kw\n",
            "  }\n",
            "  with {\n",
            "    pts[0].x += 42\n",
            "    let k: u32 = pts[0].x\n",
            "  } {\n",
            "    out += k\n",
            "  }\n",
            "  local k: u32 = pts[0].x {\n",
            "    out += k\n",
            "    pts[0].x += 5\n",
            "  } delocal k = pts[0].x - 5\n",
            "  local kw: u64 = pts[0].w {\n",
            "    wout += kw\n",
            "    pts[0].w += 7\n",
            "  } delocal kw = pts[0].w - 7\n",
            "}\n",
        ),
    );
    let path = staged.path().to_str().unwrap();
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{lang}: {bindings:?}");
        let body = if lang == "c" {
            concat!(
                "KernelState s = {0};\n",
                "assert(kernel_forward(&s) == 0);\n",
                "assert(s.out == 486 && s.wout == UINT64_C(4294967307));\n",
                "assert(s.pts[0].x == 116 && s.pts[1].x == 222);\n",
                "assert(s.pts[0].w == 17 && s.pts[1].w == UINT64_C(4294967297));\n",
                "assert(kernel_backward(&s) == 0);\n",
                "assert(s.out == 0 && s.wout == 0 && s.pts[0].x == 0 && s.pts[1].x == 0 && s.pts[0].w == 0 && s.pts[1].w == 0);\n",
            )
        } else {
            concat!(
                "let mut s = KernelState::default();\n",
                "let before = s.clone();\n",
                "assert_eq!(kernel_forward(&mut s), Ok(()));\n",
                "assert_eq!(s.out, 486);\n",
                "assert_eq!(s.wout, 4294967307);\n",
                "assert_eq!((s.pts[0].x, s.pts[1].x), (116, 222));\n",
                "assert_eq!((s.pts[0].w, s.pts[1].w), (17, 4294967297));\n",
                "assert_eq!(kernel_backward(&mut s), Ok(()));\n",
                "assert_eq!(s, before);\n",
            )
        };
        crate::bindgen_native::compile_with_c_flags(
            lang,
            &bindings.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
    let program = recant_syntax::parse_file_checked(
        staged.path(),
        &std::fs::read_to_string(staged.path()).unwrap(),
    )
    .unwrap();
    let nvars = program.vars.len();
    let zeros = vec!["0"; nvars].join(",");
    let init_store = format!("{zeros} m 0,0,0,0,0,0");
    for engine in ["mir", "emu"] {
        let mut args = vec!["run", path, "--engine", engine, "--store", &init_store];
        if engine == "mir" {
            args.extend(["--fuel", "256", "--budget", "64"]);
        }
        let fwd = recant(&args);
        assert_eq!(fwd.code, Exit::Ok, "{engine} fwd: {fwd:?}");
        let out_words = match recant_ast::runs::outcome(fwd.out.trim()).unwrap() {
            recant_ast::runs::Outcome::Ok(ws) => ws,
            other => panic!("{engine}: {other:?}"),
        };
        assert_eq!(out_words[1], 486, "{engine}: {out_words:?}");
        assert_eq!(
            (out_words[2], out_words[3]),
            (11, 1),
            "{engine} wout: {out_words:?}"
        );
        assert_eq!(
            &out_words[nvars..],
            &[116, 222, 17, 0, 1, 1],
            "{engine} mem: {out_words:?}"
        );
        let end_vars = out_words[..nvars]
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let end_mem = out_words[nvars..]
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let end_store = format!("{end_vars} m {end_mem}");
        let mut bwd_args = vec![
            "run",
            path,
            "--engine",
            engine,
            "--backward",
            "--store",
            &end_store,
        ];
        if engine == "mir" {
            bwd_args.extend(["--fuel", "256", "--budget", "64"]);
        }
        let bwd = recant(&bwd_args);
        assert_eq!(bwd.code, Exit::Ok, "{engine} bwd: {bwd:?}");
        let back_words = match recant_ast::runs::outcome(bwd.out.trim()).unwrap() {
            recant_ast::runs::Outcome::Ok(ws) => ws,
            other => panic!("{engine} bwd: {other:?}"),
        };
        assert!(
            back_words.iter().all(|&w| w == 0),
            "{engine} bwd did not restore zeros: {back_words:?}"
        );
    }
}

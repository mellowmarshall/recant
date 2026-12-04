use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn showcase() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_exprs.rc")
}

#[test]
fn const_exprs_showcase_mir_emu() {
    let result = recant(&["test", showcase().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_exprs_bindgen_c99_ubsan_and_safe_rust_round_trips() {
    for lang in ["c", "rust"] {
        let result = recant(&[
            "bindgen",
            showcase().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.samples[0] = 3; s.samples[3] = 14; s.out = 5; assert(kernel_forward(&s) == 0); assert(s.out == 20); assert(s.points[2].x == 7); assert(s.points[3].x == 0); assert(kernel_backward(&s) == 0); assert(s.out == 5); for(int i=0;i<8;i++) assert(s.points[i].x == 0); assert(s.samples[0] == 3 && s.samples[3] == 14);"
        } else {
            "let mut s = KernelState::default(); s.samples[0] = 3; s.samples[3] = 14; s.out = 5; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 20); assert_eq!(s.points[2].x, 7); assert_eq!(s.points[3].x, 0); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        crate::bindgen_native::compile_with_c_flags(
            lang,
            &result.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn const_exprs_doc_signatures() {
    let source = std::fs::read_to_string(showcase()).unwrap()
        + "\nfn words<const N: u32>(buf: &[u32; N * 2]) {}\n";
    let file = Temp::with("const-exprs-doc.rc", &source);
    for args in [
        vec!["--json"],
        vec!["--format", "md"],
        vec!["--format", "html"],
    ] {
        let mut full = vec!["doc", file.path().to_str().unwrap()];
        full.extend(args);
        let result = recant(&full);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("[Point; N * 2]"), "{result:?}");
        assert!(result.out.contains("[u32; N * 2]"), "{result:?}");
        assert!(result.out.contains("N * 16"), "{result:?}");
        assert!(!result.out.contains("N*2"), "{result:?}");
    }
    let legacy = Temp::with(
        "const-exprs-doc-ed2026.rc",
        "const WIDTH = 4\narray a[WIDTH * 2]\nprocedure step(array u32 b[WIDTH * 2])\nskip\nprocedure main\nskip\n",
    );
    let result = recant(&["doc", legacy.path().to_str().unwrap(), "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.contains("WIDTH * 2"), "{result:?}");
    assert!(!result.out.contains("WIDTH*2"), "{result:?}");
}

#[test]
fn const_exprs_private_imports_and_aliases() {
    let dir = Temp::new("const-exprs-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("leaf.rc"),
        "edition \"2027\"\nconst N = 2\nconst K = 1\nstruct Point { x: u32 }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("mid.rc"),
        r#"edition "2027"
import "leaf.rc" as leaf
type Pair = [leaf::Point; leaf::N * 2]
type Words = [u32; (1 << leaf::K)]
struct Scene { pts: Pair, words: Words }
fn apply<const N: u32>(pts: &mut [leaf::Point; N * 2], out: &mut u32) {
  for i in 0..leaf::N + 1 { pts[i].x += (1 << leaf::K) }
  cant add::<N / 2>(out)
}
fn add<const H: u32>(dst: &mut u32) { dst += H }
"#,
    )
    .unwrap();
    let path = dir.path().join("main.rc");
    std::fs::write(&path, "edition \"2027\"\nimport \"mid.rc\" as mid\ns: mid::Scene\nout: u32\nfn main() { cant mid::apply::<2>(&mut s.pts, &mut out) }\n").unwrap();
    for lang in ["c", "rust"] {
        let result = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        crate::bindgen_native::compile_with_c_flags(
            lang,
            &result.out,
            if lang == "c" {
                "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 1 && s.s.pts[2].x == 2); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.s.pts[2].x == 0);"
            } else {
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 1); assert_eq!(s.s.pts[2].x, 2); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            },
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
    std::fs::write(
        &path,
        "edition \"2027\"\nimport \"mid.rc\" as mid\nfn main() {}\n",
    )
    .unwrap();
    for bad in [
        "type Bad = [u32; leaf::N / 0]",
        "type Bad = [leaf::Point; leaf::N / 0]",
        "struct Bad { words: [u32; leaf::N / 0] }",
        "struct Bad { pts: [leaf::Point; leaf::N / 0] }",
    ] {
        std::fs::write(
            dir.path().join("mid.rc"),
            format!("edition \"2027\"\nimport \"leaf.rc\" as leaf\n{bad}\n"),
        )
        .unwrap();
        let result = recant(&["check", path.to_str().unwrap(), "--json"]);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        assert!(result.out.contains("invalid-const"), "{result:?}");
        assert!(result.out.contains("in imported file"), "{result:?}");
    }
}

#[test]
fn const_exprs_padded_imported_aliases_never_leak_out_of_bounds_spans() {
    let dir = Temp::new("const-exprs-padded-import-spans");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("leaf.rc"),
        "edition \"2027\"\nconst N = 2\nstruct Point { x: u32 }\n",
    )
    .unwrap();
    let pad = "// ".to_string() + &"x".repeat(72) + "\n";
    let padding = pad.repeat(80);
    let path = dir.path().join("main.rc");
    for (mid_body, main_body, expected_code) in [
        (
            "type Bad = [u32; leaf::N / 0]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
        (
            "type Bad = [leaf::Point; leaf::N / 0]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
        (
            "struct S { pts: [leaf::Point; leaf::N / 0] }\ntype Bad = [leaf::Point; leaf::N / 0]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
        (
            "type Bad = [u32; 2 - 2]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-014",
        ),
        (
            "type Bad = [leaf::Point; 2 - 2]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-014",
        ),
        (
            "type Bad = [u32; leaf::N / 0]",
            "type Local = mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
    ] {
        std::fs::write(
            dir.path().join("mid.rc"),
            format!("edition \"2027\"\nimport \"leaf.rc\" as leaf\n{padding}{mid_body}\n"),
        )
        .unwrap();
        let main_src = format!("edition \"2027\"\nimport \"mid.rc\" as mid\n{main_body}\n");
        std::fs::write(&path, &main_src).unwrap();
        let result = recant(&["check", path.to_str().unwrap(), "--json"]);
        assert_eq!(result.code, Exit::Diagnostics, "{mid_body}: {result:?}");
        assert!(
            result.out.contains(expected_code),
            "{mid_body}: {}",
            result.out
        );
        let diags = recant_syntax::parse_file_checked(&path, &main_src).unwrap_err();
        assert!(!diags.is_empty(), "{mid_body}: {result:?}");
        for d in &diags {
            assert!(
                d.span.start <= d.span.end && d.span.end <= main_src.len(),
                "out-of-bounds span {:?} > {} in {mid_body}: {d:?}",
                d.span,
                main_src.len()
            );
        }
        let mut rest = result.out.as_str();
        let mut span_count = 0;
        while let Some(at) = rest.find("\"span\":{\"start\":") {
            rest = &rest[at + "\"span\":{\"start\":".len()..];
            let comma = rest.find(",\"end\":").unwrap();
            let start: usize = rest[..comma].parse().unwrap();
            rest = &rest[comma + ",\"end\":".len()..];
            let close = rest.find('}').unwrap();
            let end: usize = rest[..close].parse().unwrap();
            assert!(
                start <= end && end <= main_src.len(),
                "out-of-bounds JSON span {start}..{end} > {} in {mid_body}: {}",
                main_src.len(),
                result.out
            );
            span_count += 1;
        }
        assert!(span_count >= diags.len(), "{mid_body}: {}", result.out);
    }
}

#[test]
fn const_exprs_imported_byte_length_alias_keeps_len_token() {
    let dir = Temp::new("const-exprs-imported-len-token");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("mid.rc"),
        "edition \"2027\"\nstruct Point { x: u32 }\ntype A = [Point; (len(b\"abc\"))]\n",
    )
    .unwrap();
    let path = dir.path().join("main.rc");
    std::fs::write(
        &path,
        "edition \"2027\"\nimport \"mid.rc\" as mid\na: mid::A\nb: [mid::Point; ((b\"abc\"))]\nfn main() {}\n",
    )
    .unwrap();
    let result = recant(&["check", path.to_str().unwrap(), "--json"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(result.out.contains("R-WF-017"), "{result:?}");
}

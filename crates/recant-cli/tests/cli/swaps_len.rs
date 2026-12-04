use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

#[test]
fn swaps_len_showcase_and_native() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/swaps_len_assoc_consts.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.p.x == 0); assert(s.q.y == 0); assert(s.a[0] == 0); assert(kernel_backward(&s) == 0); assert(s.p.x == 0); assert(s.q.y == 0); assert(s.a[0] == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s, before); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(lang, &binding.out, body, &["-fsanitize=undefined"]);
    }
}

#[test]
fn swaps_len_same_index_bounds_and_noop() {
    let dir = Temp::new("swaps-len-bounds");
    std::fs::create_dir_all(dir.path()).unwrap();
    let path = dir.path().join("main.rc");
    for (index, expected) in [(0, Exit::Ok), (99, Exit::Stop)] {
        std::fs::write(&path, format!("edition \"2027\"\na: [u32; 2]\n#[budget(erased_bits <= 0)]\nfn main() {{ a[0] += 9; a[{index}] <=> a[{index}]; a[0] -= 9 }}\n")).unwrap();
        let program =
            recant_syntax::parse_checked(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let store = format!("{} m 0,0", vec!["0"; program.vars.len()].join(","));
        for engine in ["mir", "emu"] {
            let result = recant(&[
                "run",
                path.to_str().unwrap(),
                "--engine",
                engine,
                "--store",
                &store,
            ]);
            assert_eq!(result.code, expected, "{result:?}");
        }
    }
}

#[test]
fn swaps_len_padded_imports_and_bindings() {
    let dir = Temp::new("swaps-len-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let library = format!(
        "{}edition \"2027\"\nstruct Point {{ x: u32 }}\nstruct Ring<const N: u32> {{ buf: [u32; N] }}\nimpl Point {{ const DIMS = 2 fn add(&mut self) {{ self.x += Self::DIMS }} }}\nimpl<const N: u32> Ring<N> {{ const CAPACITY = N }}\n",
        "\n".repeat(80)
    );
    std::fs::write(dir.path().join("leaf.rc"), library).unwrap();
    std::fs::write(dir.path().join("mid.rc"), "edition \"2027\"\nimport \"leaf.rc\" as private\nstruct Mesh { p: private::Point }\nimpl Mesh { const DIMS = private::Point::DIMS const CAPACITY = private::Ring::<4>::CAPACITY fn add(&mut self) { cant self.p.add() } }\n").unwrap();
    let path = dir.path().join("main.rc");
    for (import, ty, value, capacity, field) in [
        (
            "import \"leaf.rc\"",
            "Point",
            "Point::DIMS",
            "Ring::<4>::CAPACITY",
            "p.x",
        ),
        (
            "import \"leaf.rc\" as geom",
            "geom::Point",
            "geom::Point::DIMS",
            "geom::Ring::<4>::CAPACITY",
            "p.x",
        ),
        (
            "import \"mid.rc\" as geom",
            "geom::Mesh",
            "geom::Mesh::DIMS",
            "geom::Mesh::CAPACITY",
            "p.p.x",
        ),
    ] {
        std::fs::write(&path, format!("edition \"2027\"\n{import}\np: {ty}\nx: u32\nfn main() {{ cant p.add(); x += {value} + {capacity} }}\n")).unwrap();
        for lang in ["c", "rust"] {
            let binding = recant(&[
                "bindgen",
                path.to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                "kernel",
            ]);
            assert_eq!(binding.code, Exit::Ok, "{binding:?}");
            assert!(!binding.out.contains("$0::"), "{}", binding.out);
            let body = if lang == "c" {
                format!(
                    "KernelState s = {{0}}; assert(kernel_forward(&s) == 0); assert(s.{field} == 2); assert(s.x == 6); assert(kernel_backward(&s) == 0); assert(s.{field} == 0); assert(s.x == 0);"
                )
            } else {
                format!(
                    "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.{field}, 2); assert_eq!(s.x, 6); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
                )
            };
            compile_with_c_flags(lang, &binding.out, &body, &["-fsanitize=undefined"]);
        }
    }
}

#[test]
fn swaps_len_documentation_formats() {
    let dir = Temp::new("swaps-len-doc");
    std::fs::create_dir_all(dir.path()).unwrap();
    let source = dir.path().join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("lib.rc"),
        "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { const DIMS = 2 }\n",
    )
    .unwrap();
    let output = dir.path().join("docs");
    let result = recant(&[
        "doc",
        source.to_str().unwrap(),
        "--out",
        output.to_str().unwrap(),
        "--format",
        "both",
        "--json",
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    fn contents(path: &Path, suffix: &str) -> String {
        let mut out = String::new();
        for item in std::fs::read_dir(path).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                out += &contents(&path, suffix);
            } else if path.extension().is_some_and(|e| e == suffix) {
                out += &std::fs::read_to_string(path).unwrap();
            }
        }
        out
    }
    for suffix in ["json", "md", "html"] {
        assert!(
            contents(&output, suffix).contains("Point::DIMS"),
            "{suffix}"
        );
    }
}

#[test]
fn swaps_len_nonzero_composite_native_results() {
    let dir = Temp::new("swaps-len-values");
    std::fs::create_dir_all(dir.path()).unwrap();
    let path = dir.path().join("main.rc");
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u64 }\nstruct Mesh { pts: [Point; 3] }\nstruct Buffer { a: [u32; 2], n: u32 }\np: Point\nq: Point\nmesh: Mesh\na: [u32; 2]\nb: [u32; 2]\nleft: Buffer\nright: Buffer\nfn main() { p <=> q; p <=> mesh.pts[1]; mesh.pts[0] <=> mesh.pts[2]; mesh.pts[1] <=> mesh.pts[1]; a[0] <=> a[1]; a[0] <=> b[1]; left <=> right }";
    std::fs::write(&path, source).unwrap();
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.p.x = 11; s.q.x = 22; s.mesh.pts[0].x = 33; s.mesh.pts[1].x = 44; s.mesh.pts[2].x = 55; s.a[0] = 3; s.a[1] = 7; s.b[1] = 9; s.left.a[0] = 81; s.right.a[0] = 19; s.left.n = 4; s.right.n = 6; assert(kernel_forward(&s) == 0); assert(s.p.x == 44 && s.q.x == 11 && s.mesh.pts[1].x == 22); assert(s.mesh.pts[0].x == 55 && s.mesh.pts[2].x == 33); assert(s.a[0] == 9 && s.a[1] == 3 && s.b[1] == 7); assert(s.left.a[0] == 19 && s.right.a[0] == 81 && s.left.n == 6 && s.right.n == 4); assert(kernel_backward(&s) == 0); assert(s.p.x == 11 && s.q.x == 22 && s.mesh.pts[1].x == 44); assert(s.a[0] == 3 && s.a[1] == 7 && s.b[1] == 9); assert(s.left.a[0] == 81 && s.right.a[0] == 19);"
        } else {
            "let mut s = KernelState::default(); s.p.x = 11; s.q.x = 22; s.mesh.pts[0].x = 33; s.mesh.pts[1].x = 44; s.mesh.pts[2].x = 55; s.p.y = 4294967297; s.q.y = 8589934595; s.mesh.pts[1].y = 12884901893; s.a[0] = 3; s.a[1] = 7; s.b[1] = 9; s.left.a[0] = 81; s.right.a[0] = 19; s.left.n = 4; s.right.n = 6; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!((s.p.x,s.q.x,s.mesh.pts[1].x),(44,11,22)); assert_eq!((s.p.y,s.q.y,s.mesh.pts[1].y),(12884901893,4294967297,8589934595)); assert_eq!((s.mesh.pts[0].x,s.mesh.pts[2].x),(55,33)); assert_eq!((s.a[0],s.a[1],s.b[1]),(9,3,7)); assert_eq!((s.left.a[0],s.right.a[0],s.left.n,s.right.n),(19,81,6,4)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s,before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn swaps_len_import_diagnostics_are_anchored() {
    let dir = Temp::new("swaps-len-import-diagnostics");
    std::fs::create_dir_all(dir.path()).unwrap();
    let main = dir.path().join("main.rc");
    let root = "edition \"2027\"\nimport \"middle.rc\" as mid\nfn main() {}\n";
    std::fs::write(&main, root).unwrap();
    std::fs::write(
        dir.path().join("middle.rc"),
        "edition \"2027\"\nimport \"leaf.rc\" as hidden\n",
    )
    .unwrap();
    for invalid in [
        "struct P { x: u32 }\nimpl P { const BAD = missing }",
        "struct P<const N: u32> { x: u32 }\nimpl<const N: u32> P<N> { const BAD = missing }",
        "struct P { x: u32 }\nfn bad(p: &P, q: &mut P) { p <=> q }",
    ] {
        std::fs::write(
            dir.path().join("leaf.rc"),
            format!("{}edition \"2027\"\n{invalid}\n", "\n".repeat(80)),
        )
        .unwrap();
        let root = if invalid.contains("fn bad") {
            "edition \"2027\"\nimport \"leaf.rc\" as geom\np: geom::P\nq: geom::P\nfn main() { cant geom::bad(&p, &mut q) }\n"
        } else {
            root
        };
        std::fs::write(&main, root).unwrap();
        let errors = recant_syntax::parse_file_checked(&main, root).expect_err(invalid);
        for error in errors {
            assert!(
                error.span.start <= error.span.end && error.span.end <= root.len(),
                "{error:?}"
            );
            assert!(
                !error.message.contains("$0::") && !error.message.contains("$1::"),
                "{error:?}"
            );
            assert!(error.message.contains("leaf.rc"), "{error:?}");
        }
    }
}

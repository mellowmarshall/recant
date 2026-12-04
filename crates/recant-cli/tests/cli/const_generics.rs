use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const HOST: &str = r#"edition "2027"
struct Record { value: u32 }
enum Mode { Idle, Add(u32) }
r: Record
mode: Mode
a: [u32; 2]
b: [u32; 4]
fn add<const N: u32>(buf: &[u32; N], dst: &mut Record, mval: &Mode) {
  for i in 0..N { dst.value += N }
  match mval { Mode::Idle => {}, Mode::Add(amount) => { dst.value += amount } }
}
fn main() {
  cant add(&a, &mut r, &mode)
  cant add::<4>(&b, &mut r, &mode)
}
"#;

#[test]
fn const_generics_showcase_runs_on_both_engines() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generics.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_generics_bindgen_compiles_and_round_trips_records_and_enums() {
    let file = Temp::with("const-generics-host.rc", HOST);
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.r.value = 7; s.a[0] = 3; s.b[3] = 9;\nassert(kernel_forward(&s) == 0); assert(s.r.value == 27);\nassert(kernel_backward(&s) == 0); assert(s.r.value == 7); assert(s.a[0] == 3); assert(s.b[3] == 9);\n"
        } else {
            "let mut s = KernelState::default(); s.r.value = 7; s.a[0] = 3; s.b[3] = 9;\nlet before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.r.value, 27);\nassert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);\n"
        };
        compile_with_c_flags(lang, &bindings.out, body, &["-fsanitize=undefined"]);
    }
}

#[test]
fn const_generics_doc_keeps_source_signatures() {
    let file = Temp::with("const-generics-doc.rc", HOST);
    let json = recant(&["doc", file.path().to_str().unwrap(), "--json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    assert!(json.out.contains("fn add<const N: u32>"), "{json:?}");
    for (format, signature) in [
        ("md", "fn add<const N: u32>"),
        ("html", "fn add&lt;const N: u32&gt;"),
    ] {
        let result = recant(&["doc", file.path().to_str().unwrap(), "--format", format]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains(signature), "{result:?}");
    }
}

#[test]
fn const_generics_flat_and_private_nested_imports() {
    let dir = Temp::new("const-generics-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = dir.path().join("leaf.rc");
    let mid = dir.path().join("mid.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(
        &leaf,
        "edition \"2027\"\nfn sum<const N: u32>(a: &[u32; N], out: &mut u32) { out += N }\n",
    )
    .unwrap();
    std::fs::write(&mid, "edition \"2027\"\nimport \"leaf.rc\" as leaf\nfn pass<const N: u32>(a: &[u32; N], out: &mut u32) { cant leaf::sum(a, out) }\n").unwrap();
    for (import, callee) in [
        ("import \"leaf.rc\"", "sum"),
        ("import \"mid.rc\" as mid", "mid::pass"),
    ] {
        let source = format!(
            "edition \"2027\"\n{import}\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}\n// run: [3] -> [7]\n"
        );
        std::fs::write(&main, &source).unwrap();
        let test = recant(&["test", main.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(test.code, Exit::Ok, "{test:?}");
    }
    for callee in ["leaf::sum", "mid::leaf::sum", "sum"] {
        std::fs::write(&main, format!("edition \"2027\"\nimport \"mid.rc\" as mid\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}")).unwrap();
        let check = recant(&["check", main.to_str().unwrap(), "--json"]);
        assert_eq!(check.code, Exit::Diagnostics, "{check:?}");
        assert!(check.out.contains("unknown-procedure"), "{check:?}");
    }
}

#[test]
fn const_generics_imported_names_cannot_capture_parameters() {
    let dir = Temp::new("const-generics-collisions");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = dir.path().join("leaf.rc");
    let mid = dir.path().join("mid.rc");
    let main = dir.path().join("main.rc");
    for declaration in ["const N = 8", "fn N() {}"] {
        std::fs::write(&leaf, format!("edition \"2027\"\n{declaration}\n")).unwrap();
        std::fs::write(
            &mid,
            "edition \"2027\"\nimport \"leaf.rc\"\nfn sum<const N: u32>() {}\n",
        )
        .unwrap();
        for source in [
            "edition \"2027\"\nimport \"mid.rc\" as mid\nfn main() {}",
            "edition \"2027\"\nimport \"leaf.rc\"\nfn f<const N: u32>() {}\nfn main() {}",
        ] {
            std::fs::write(&main, source).unwrap();
            let checked = recant(&["check", main.to_str().unwrap(), "--json"]);
            assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
            assert!(checked.out.contains("duplicate"), "{checked:?}");
        }
    }
}

const GENERIC_RECORD_ARRAYS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Mesh { pts: [Point; 2] }
enum Mode { Idle, Step(u32) }
mesh: Mesh
more: [Point; 3]
modes: [Mode; 2]
scratch: Mode
dx: u32
total: u32
fn translate<const N: u32>(pts: &mut [Point; N], delta: &u32) {
  for i in 0..N {
    pts[i].x += delta
    pts[i].y += N
  }
}
fn sum_modes<const N: u32>(ms: &mut [Mode; N], cur: &mut Mode, out: &mut u32) {
  for i in 0..N {
    with {
      cur <=> ms[i]
    } {
      match cur {
        Mode::Idle => {},
        Mode::Step(v) => { out += v },
      }
    }
  }
}
fn main() {
  cant translate(&mut mesh.pts, &dx)
  cant translate::<3>(&mut more, &dx)
  cant sum_modes(&mut modes, &mut scratch, &mut total)
}
"#;

#[test]
fn const_generics_with_record_arrays_mir_emu_and_bindgen() {
    let file = Temp::with("const-generics-record-arrays.rc", GENERIC_RECORD_ARRAYS);
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let run_src = format!(
        "{GENERIC_RECORD_ARRAYS}\n// run: [0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0] m [1, 2, 10, 20, 100, 200, 300, 1, 2, 3, 0, 1, 0, 9] -> [0, 0, 5, 9, 0, 0, 0, 0, 0, 0, 0] m [6, 7, 12, 22, 105, 205, 305, 4, 5, 6, 0, 1, 0, 9]\n"
    );
    let run_file = Temp::with("const-generics-record-arrays-run.rc", &run_src);
    let tested = recant(&[
        "test",
        run_file.path().to_str().unwrap(),
        "--engine",
        "both",
    ]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "mesh",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "MeshState s = {0}; s.dx = 5; s.mesh.pts[0].x = 1; s.mesh.pts[1].x = 2; s.more[2].x = 30; s.modes[1].tag = 1; s.modes[1].p0 = 9;\nassert(mesh_forward(&s) == 0); assert(s.mesh.pts[0].x == 6); assert(s.mesh.pts[0].y == 2); assert(s.more[2].x == 35); assert(s.more[2].y == 3); assert(s.total == 9);\nassert(mesh_backward(&s) == 0); assert(s.mesh.pts[0].x == 1); assert(s.mesh.pts[0].y == 0); assert(s.more[2].x == 30); assert(s.more[2].y == 0); assert(s.total == 0);\n"
        } else {
            "let mut s = MeshState::default(); s.dx = 5; s.mesh.pts[0].x = 1; s.mesh.pts[1].x = 2; s.more[2].x = 30; s.modes[1].tag = 1; s.modes[1].p0 = 9;\nlet before = s.clone(); assert_eq!(mesh_forward(&mut s), Ok(())); assert_eq!(s.mesh.pts[0].x, 6); assert_eq!(s.mesh.pts[0].y, 2); assert_eq!(s.more[2].x, 35); assert_eq!(s.more[2].y, 3); assert_eq!(s.total, 9);\nassert_eq!(mesh_backward(&mut s), Ok(())); assert_eq!(s, before);\n"
        };
        compile_with_c_flags(lang, &bindings.out, body, &["-fsanitize=undefined"]);
    }
    let bad = "edition \"2027\"\nstruct Point { x: u32 }\nmore: [Point; 3]\ndx: u32\nfn translate<const N: u32>(pts: &mut [Point; N], delta: &u32) { for i in 0..N { pts[i].x += delta } }\nfn main() { cant translate::<4>(&mut more, &dx) }\n";
    let bad_file = Temp::with("const-generics-record-arrays-bad.rc", bad);
    let bad_res = recant(&["check", bad_file.path().to_str().unwrap(), "--json"]);
    assert_eq!(bad_res.code, Exit::Diagnostics, "{bad_res:?}");
    assert!(bad_res.out.contains("array-size"), "{bad_res:?}");
}

#[test]
fn const_generics_anchor_duplicate_imported_procedures_inside_root_file() {
    let dir = Temp::new("const-generics-anchored-dup");
    std::fs::create_dir_all(dir.path()).unwrap();
    let a = dir.path().join("a.rc");
    let b = dir.path().join("b.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(&a, "edition \"2027\"\nfn g<const N: u32>() {}\n").unwrap();
    let pad = "// filler\n".repeat(40);
    std::fs::write(
        &b,
        format!("edition \"2027\"\n{pad}fn g<const N: u32>() {{}}\n"),
    )
    .unwrap();
    let root_src = "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\"\nfn main() {}\n";
    std::fs::write(&main, root_src).unwrap();
    let res = recant(&["check", main.to_str().unwrap(), "--json"]);
    assert_eq!(res.code, Exit::Diagnostics, "{res:?}");
    assert!(res.out.contains("in imported file"), "{res:?}");
    assert!(res.out.contains("b.rc"), "{res:?}");
    assert!(res.out.contains("\"line\":3"), "{res:?}");
}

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

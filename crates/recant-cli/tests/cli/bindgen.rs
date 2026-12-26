use crate::bindgen_native::NativeBatch;
use crate::bindgen_vectors::Dir;
use crate::support::{Temp, example, examples_dir, recant};
use recant_cli::exit::Exit;

#[path = "bindgen_c_rust_core.rs"]
mod c_rust_core;
#[path = "bindgen_c_rust_cases.rs"]
mod cases;

#[test]
fn bindgen_native_batch() {
    let mut batch = NativeBatch::default();
    c_rust_core::push_committed_and_core(&mut batch);
    cases::push_tagged(&mut batch);
    cases::push_consts_and_enums(&mut batch);
    batch.finish();
}

#[test]
fn bindgen_cli_errors() {
    let source = examples_dir().join("scoped/frame_struct.rc");
    let source = source.to_str().expect("path");
    for args in [
        vec!["bindgen", source, "--lang", "invalid"],
        vec!["bindgen", "--lang", "c"],
        vec!["bindgen", source],
        vec!["bindgen", source, "--lang", "c", "--lang", "c"],
        vec!["bindgen", source, "--lang", "c", "--name", "x;bad"],
        vec!["bindgen", source, "--lang", "rust", "--name", "match"],
        vec!["bindgen", source, "--lang", "c", "--out", source],
    ] {
        assert_eq!(recant(&args).code, Exit::Usage, "{args:?}");
    }
    let missing = Temp::new("missing.rc");
    assert_eq!(
        recant(&[
            "bindgen",
            missing.path().to_str().expect("path"),
            "--lang",
            "c"
        ])
        .code,
        Exit::Io
    );
    let broken = Temp::with(
        "broken.rc",
        &example("scoped/frame_struct.rc").replace("procedure main", "procedure {"),
    );
    let r = recant(&[
        "bindgen",
        broken.path().to_str().expect("path"),
        "--lang",
        "rust",
    ]);
    assert_eq!(r.code, Exit::Diagnostics);
    assert!(!r.err.is_empty());
    assert!(r.out.is_empty());

    let dir = Dir::new("bindgen-hardlink");
    let orig = dir.write("orig.rc", "x\nprocedure main\n  x += 1\n");
    let link = dir.path().join("hardlink.rc");
    std::fs::hard_link(&orig, &link).expect("hardlink");
    let r = recant(&[
        "bindgen",
        orig.to_str().unwrap(),
        "--lang",
        "c",
        "--out",
        link.to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert_eq!(
        std::fs::read_to_string(&orig).expect("read orig"),
        "x\nprocedure main\n  x += 1\n"
    );
}

#[test]
fn bindgen_unsupported_kernels_fail_without_output() {
    for (file, message) in [
        ("rec_in_loop.rc", "recursive"),
        ("memory/array_reverse.rc", "raw data memory"),
    ] {
        let path = examples_dir().join(file);
        let r = recant(&["bindgen", path.to_str().expect("path"), "--lang", "c"]);
        assert_ne!(r.code, Exit::Ok, "{r:?}");
        assert!(r.err.contains(message), "{r:?}");
        assert!(r.out.is_empty());
    }
}

#[test]
fn bindgen_rejects_c_macros_and_tagged_identifiers() {
    let dir = Dir::new("bindgen-ident-reject");
    for macro_name in [
        "SIZE_MAX",
        "INT32_MAX",
        "INT32_MIN",
        "UINT8_MAX",
        "PTRDIFF_MAX",
        "offsetof",
    ] {
        let rc = dir.write(
            &format!("macro_{macro_name}.rc"),
            &format!("{macro_name}\nprocedure main\n  {macro_name} += 1\n"),
        );
        let r = recant(&["bindgen", rc.to_str().unwrap(), "--lang", "c"]);
        assert_ne!(r.code, Exit::Ok, "{macro_name}: {r:?}");
        assert!(r.err.contains("unsupported host identifier"), "{r:?}");
    }
    for (decl, lang, message) in [
        (
            "enum NULL { Idle, On(u32) }\ns: NULL",
            "c",
            "unsupported host identifier `NULL`",
        ),
        (
            "enum dyn { Idle, On(u32) }\ns: dyn",
            "rust",
            "unsupported host identifier `dyn`",
        ),
        (
            "enum Stop { Idle, On(u32) }\ns: Stop",
            "c",
            "conflicts with RecantStop",
        ),
        (
            "enum Mode { Idle, On(u32) }\nkernel_RECANT_BINDINGS_H: Mode",
            "c",
            "conflicts with the include guard kernel_RECANT_BINDINGS_H",
        ),
    ] {
        let file = dir.write(
            "ident.rc",
            &format!("edition \"2027\"\n{decl}\nx: u32\nfn main() {{ x += 1 }}\n"),
        );
        let name = if decl.contains("Stop") {
            "recant"
        } else {
            "kernel"
        };
        let r = recant(&[
            "bindgen",
            file.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            name,
        ]);
        assert_ne!(r.code, Exit::Ok, "{decl} {lang}: {r:?}");
        assert!(r.err.contains(message), "{decl} {lang}: {r:?}");
    }
}

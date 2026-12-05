use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_tables.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        for erased in ["crc32_entry", "popcount", "fib", "const_fn_lib"] {
            assert!(!binding.out.contains(erased), "const fn leaked: {erased}");
        }
        let body = if lang == "c" {
            format!(
                "KernelState s = {{0}}; assert(kernel_forward(&s) == 0); assert(s.out == {expected}); assert(kernel_backward(&s) == 0); assert(s.out == 0);"
            )
        } else {
            format!(
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, {expected}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            )
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn const_fn_four_engines_showcase() {
    let file = Temp::with("const-fn-tables.rc", SHOWCASE);
    engines(&file, 0);
    let file = Temp::with(
        "const-fn-values.rc",
        &SHOWCASE
            .replace("fn main() {", "fn unused() {")
            .replace(
                "// run: [0, 0, 0, 0] -> [0, 0, 0, 0]",
                "fn main() { out ^= CRC[7]; out += POP[255] + fib(8) + MAT[2][3] }\n// run: [0, 0, 0, 0] -> [2657392075, 0, 0, 0]",
            ),
    );
    engines(&file, 2657392075);
}

#[test]
fn const_fn_four_engines_imports() {
    let library = Temp::with(
        "const-fn-lib.rc",
        "edition \"2027\"\nconst BASE = 9\nconst fn const_fn_lib(n: u32) -> u32 { n + BASE }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let file = Temp::with(
        "const-fn-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{name}\" as lib\nconst T: [u32; 4] = [lib::const_fn_lib(i) for i in 0..4]\nout: u32\nfn main() {{ out += T[3] + lib::const_fn_lib(2) }}\n// run: [0] -> [23]\n"
        ),
    );
    engines(&file, 23);
}

#[test]
fn const_fn_doc_lint_and_format() {
    let file = Temp::with("const-fn-tools.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["lint", path, "--json"],
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "doc" {
            assert!(
                result.out.contains("const fn crc32_entry(idx: u32) -> u32"),
                "{result:?}"
            );
        }
    }
}

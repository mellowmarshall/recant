use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_records.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        for name in ["ORIGIN", "PAIR", "PTS", "ZERO", "offset", "LINE"] {
            assert!(!binding.out.contains(name), "constant leaked: {name}");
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
fn const_records_four_engines_showcase() {
    engines(&Temp::with("const-records.rc", SHOWCASE), 20);
}

#[test]
fn const_records_imports_four_engines() {
    let library = Temp::with(
        "const-records-lib.rc",
        "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst ORIGIN: Point = Point { x: 1, y: 2 }\nconst PTS: [Point; 4] = [Point { x: i, y: i + 1 } for i in 0..4]\nconst PAIR: (u32, u64) = (4, 5)\nimpl Point { const ZERO: Self = Self { x: 0, y: 0 } }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    for alias in [false, true] {
        let suffix = if alias { " as lib" } else { "" };
        let prefix = if alias { "lib::" } else { "" };
        let file = Temp::with(
            "const-records-import.rc",
            &format!(
                "edition \"2027\"\nimport \"{name}\"{suffix}\nout: u32\np: {prefix}Point\ni: u32\nfn main() {{ p += {prefix}ORIGIN; p -= {prefix}ORIGIN; p ^= {prefix}Point::ZERO; p ^= {prefix}PTS[i]; p ^= {prefix}PTS[i]; out += {prefix}PTS[3].y + {prefix}PAIR.0 }}\n// run: [0, 0, 0, 0, 0, 0, 0, 0] -> [8, 0, 0, 0, 0, 0, 0, 0]\n"
            ),
        );
        engines(&file, 8);
    }
}

#[test]
fn const_records_formatter_doc_lint() {
    let file = Temp::with("const-records-tools.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["lint", path, "--json"],
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        if args[0] == "lint" {
            assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
            assert!(result.out.contains("LINT-008"), "{result:?}");
        } else {
            assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        }
        if args[0] == "doc" {
            assert!(
                result.out.contains("ORIGIN") && result.out.contains("Point::ZERO"),
                "{result:?}"
            );
        }
    }
}

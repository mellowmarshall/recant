use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_arrays_match.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust", "python"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        for name in [
            "fib_table",
            "invert_perm",
            "matmul2",
            "classify",
            "FIB",
            "INV",
            "PROD",
            "PERM",
        ] {
            assert!(!binding.out.contains(name), "constant leaked: {name}");
        }
        if lang == "python" {
            let source = Temp::with(
                "const-fn-arrays-match.py",
                &format!(
                    "{}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.out == {expected}\nassert kernel_backward(s) is None\nassert s == before\n",
                    binding.out
                ),
            );
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(source.path()),
            );
            continue;
        }
        let body = if lang == "c" {
            format!(
                "KernelState s = {{0}}; KernelState before = s; assert(kernel_forward(&s) == 0); assert(s.out == {expected}); assert(kernel_backward(&s) == 0); assert(memcmp(&s, &before, sizeof(s)) == 0);"
            )
        } else {
            format!(
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, {expected}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            )
        };
        compile_with_c_flags(
            lang,
            &format!(
                "{}{}",
                if lang == "c" {
                    "#include <string.h>\n"
                } else {
                    ""
                },
                binding.out
            ),
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn const_fn_arrays_match_five_engines_showcase() {
    engines(&Temp::with("const-fn-arrays-match.rc", SHOWCASE), 68);
}

#[test]
fn const_fn_arrays_match_five_engines_imports() {
    let library = Temp::with(
        "const-fn-arrays-match-lib.rc",
        "edition \"2027\"\nconst fn invert_perm(p: [u32; 4]) -> [u32; 4] { let mut inv: [u32; 4] = [0; 4]; for i in 0..4 { inv[p[i]] = i }; inv }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst P: [u32; 4] = [2, 0, 3, 1]\nconst T: [u32; 4] = lib::invert_perm(P)\nout: u32\nfn main() {{ out += T[0] + lib::invert_perm(P)[3] }}\n// run: [0] -> [3]\n"
    );
    engines(&Temp::with("const-fn-arrays-match-import.rc", &source), 3);
}

#[test]
fn const_fn_arrays_match_copy_by_value_five_engines() {
    let source = "edition \"2027\"\nconst fn copy() -> u32 { let a: [u32; 2] = [1, 2]; let mut b = a; b[0] += 1; let m1: [[u32; 2]; 2] = [[1, 2], [3, 4]]; let mut m2 = m1; m2[0][1] += 5; b = [8, 9]; return a[0] + b[0] + m1[0][1] + m2[0][1] }\nout: u32\nfn main() { out += copy() }\n// run: [0] -> [18]\n";
    engines(&Temp::with("const-fn-arrays-match-copy.rc", source), 18);
}

#[test]
fn const_fn_arrays_match_tools() {
    let file = Temp::with("const-fn-arrays-match-tools.rc", SHOWCASE);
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
                result.out.contains("const fn fib_table() -> [u32; 8]"),
                "{result:?}"
            );
            assert!(
                result
                    .out
                    .contains("const fn invert_perm(p: [u32; 4]) -> [u32; 4]"),
                "{result:?}"
            );
        }
    }
}

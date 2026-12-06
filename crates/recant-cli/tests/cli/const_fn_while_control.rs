use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_while_control.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for lang in ["c", "cpp", "rust", "python"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        if lang == "cpp" {
            let header = Temp::with("while.hpp", &binding.out);
            let source = Temp::with(
                "while.cpp",
                &format!(
                    "#include \"{}\"\n#include <cassert>\nint main() {{ kernel::State s; auto before = s; assert(kernel::ok(kernel::forward(s))); assert(s.out == {expected}); assert(kernel::ok(kernel::backward(s))); assert(s == before); }}\n",
                    header.path().display()
                ),
            );
            let binary = Temp::new("while-cpp");
            native(
                Command::new("g++")
                    .args([
                        "-std=c++20",
                        "-Wall",
                        "-Wextra",
                        "-Werror",
                        "-fsanitize=undefined",
                        "-fno-sanitize-recover=all",
                    ])
                    .arg(source.path())
                    .arg("-o")
                    .arg(binary.path()),
            );
            native(&mut Command::new(binary.path()));
            continue;
        }
        if lang == "python" {
            let source = Temp::with(
                "const-fn-while.py",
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

fn erased(output: &str) {
    for name in [
        "gcd",
        "modinv",
        "isqrt",
        "search",
        "skips",
        "nested",
        "GCD",
        "INVERSE",
        "ROOT",
        "FOUND",
        "SKIPS",
        "NESTED",
        "const_fn_lib",
    ] {
        assert!(!output.contains(name), "constant leaked: {name}\n{output}");
    }
}

#[test]
fn const_fn_while_control_six_engines_showcase() {
    engines(&Temp::with("const-fn-while.rc", SHOWCASE), 38);
}

#[test]
fn const_fn_while_control_six_engines_imports() {
    let library = Temp::with(
        "const-fn-while-lib.rc",
        "edition \"2027\"\nconst fn const_fn_lib(n: u32) -> u32 { let mut x = n; while x < 9 { x += 1; if x == 4 { continue }; if x == 6 { break } }; x }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst N = lib::const_fn_lib(1)\nout: u32\nfn main() {{ out += N }}\n// run: [0] -> [6]\n"
    );
    engines(&Temp::with("const-fn-while-import.rc", &source), 6);
}

#[test]
fn const_fn_while_control_tools() {
    let file = Temp::with("const-fn-while-tools.rc", SHOWCASE);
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
                result.out.contains("const fn gcd(a: u32, b: u32) -> u32"),
                "{result:?}"
            );
        }
    }
}

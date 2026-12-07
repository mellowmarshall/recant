use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_generics_showcase.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust", "python"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        if lang == "python" {
            let source = Temp::with(
                "const-fn-generics.py",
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
fn const_fn_generics_engines_and_tools() {
    let file = Temp::with("const-fn-generics.rc", SHOWCASE);
    engines(&file, 19);
    let path = file.path().to_str().unwrap();
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for args in [
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "doc" {
            assert!(result.out.contains("const fn sum"));
        }
    }
    for lang in ["cpp", "go", "js", "ts"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        match lang {
            "cpp" => cpp(&binding.out, 19),
            "go" => go(&binding.out, 19),
            _ => node(&binding.out, lang, 19),
        }
    }
}

fn erased(output: &str) {
    for name in [
        "const fn", "const N", "::<", "sum(", "dot(", "reverse(", "iota", "matmul", "RESULT",
    ] {
        assert!(
            !output.contains(name),
            "compile-time name leaked: {name}\n{output}"
        );
    }
}

fn cpp(binding: &str, expected: u32) {
    let header = Temp::with("generics.hpp", binding);
    let source = Temp::with(
        "generics.cpp",
        &format!(
            "#include <cassert>\n#include \"{}\"\nint main() {{ kernel::State s; const auto before = s; assert(kernel::ok(kernel::forward(s))); assert(s.out == {expected}); assert(kernel::ok(kernel::backward(s)) && s == before); }}\n",
            header.path().display()
        ),
    );
    let binary = Temp::new("generics-cpp");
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
}

fn go(binding: &str, expected: u32) {
    let dir = Temp::new("generics-go");
    std::fs::create_dir(dir.path()).unwrap();
    std::fs::write(dir.path().join("go.mod"), "module host.test\n\ngo 1.20\n").unwrap();
    std::fs::write(dir.path().join("kernel.go"), binding).unwrap();
    std::fs::write(dir.path().join("kernel_test.go"), "package kernel\nimport \"testing\"\nfunc TestGenerics(t *testing.T) { var s State; before := s; if !Forward(&s).Ok() || s.Out != EXPECTED { t.Fatal(s) }; if !Backward(&s).Ok() || s != before { t.Fatal(s) } }\n".replace("EXPECTED", &expected.to_string())).unwrap();
    native(
        Command::new("go")
            .args(["test", "./..."])
            .current_dir(dir.path())
            .env("GOCACHE", crate::support::go_cache())
            .env("GOPATH", dir.path().join("gopath"))
            .env("GOTMPDIR", dir.path())
            .env("GOWORK", "off")
            .env("GOTOOLCHAIN", "local"),
    );
    std::fs::remove_dir_all(dir.path()).unwrap();
}

fn node(binding: &str, lang: &str, expected: u32) {
    let host = Temp::with(
        if lang == "js" {
            "generics.mjs"
        } else {
            "generics.ts"
        },
        &format!(
            "{binding}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s);\nkernel_forward(s); assert.equal(s.out, {expected});\nkernel_backward(s); assert.deepEqual(s, before);\n"
        ),
    );
    native(
        Command::new("node")
            .arg("--experimental-strip-types")
            .arg(host.path()),
    );
}

#[test]
fn const_fn_generics_imported_all_hosts() {
    let lib = Temp::with(
        "generic-lib.rc",
        "edition \"2027\"\nconst OFFSET: u32 = 7\nconst fn helper<const M: u32>(a: [u32; M]) -> u32 { a[0] + M + OFFSET }\nconst fn sum<const N: u32>(a: [u32; N]) -> u32 { helper(a) }\nconst fn iota<const N: u32>() -> [u32; N] { [i + OFFSET for i in 0..N] }\n",
    );
    let file = Temp::with(
        "generic-main.rc",
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\nconst OFFSET: u32 = 100\nconst VALUE = lib::sum([1, 2]) + lib::iota::<6>()[5]\nconst assert VALUE == 22\nout: u32\nfn main() {{ out += VALUE }}\n// run: [0] -> [22]\n",
            lib.path().file_name().unwrap().to_str().unwrap()
        ),
    );
    engines(&file, 22);
    let path = file.path().to_str().unwrap();
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for lang in ["cpp", "go", "js", "ts"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        match lang {
            "cpp" => cpp(&binding.out, 22),
            "go" => go(&binding.out, 22),
            _ => node(&binding.out, lang, 22),
        }
    }
}

use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str =
    include_str!("../../../../spec/lang/ed2027/const_fn_destructure_showcase.rc");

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
                "const-fn-destructure.py",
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
fn const_fn_destructure_engines_and_tools() {
    let file = Temp::with("const-fn-destructure.rc", SHOWCASE);
    engines(&file, 23);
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
            assert!(result.out.contains("const fn divmod"));
        }
    }
    for lang in ["cpp", "go", "js", "ts"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        match lang {
            "cpp" => cpp(&binding.out),
            "go" => go(&binding.out),
            _ => node(&binding.out, lang),
        }
    }
}

fn erased(output: &str) {
    for name in [
        "divmod", "unpack", "original", "copied", "RESULT", "const fn",
    ] {
        assert!(
            !output.contains(name),
            "compile-time name leaked: {name}\n{output}"
        );
    }
}

fn cpp(binding: &str) {
    let header = Temp::with("destructure.hpp", binding);
    let source = Temp::with(
        "destructure.cpp",
        &format!(
            "#include <cassert>\n#include \"{}\"\nint main() {{ kernel::State s; const auto before = s; assert(kernel::ok(kernel::forward(s))); assert(s.out == 23); assert(kernel::ok(kernel::backward(s)) && s == before); }}\n",
            header.path().display()
        ),
    );
    let binary = Temp::new("destructure-cpp");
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

fn go(binding: &str) {
    let dir = Temp::new("destructure-go");
    std::fs::create_dir(dir.path()).unwrap();
    std::fs::write(dir.path().join("go.mod"), "module host.test\n\ngo 1.20\n").unwrap();
    std::fs::write(dir.path().join("kernel.go"), binding).unwrap();
    std::fs::write(dir.path().join("kernel_test.go"), "package kernel\nimport \"testing\"\nfunc TestDestructure(t *testing.T) { var s State; before := s; if !Forward(&s).Ok() || s.Out != 23 { t.Fatal(s) }; if !Backward(&s).Ok() || s != before { t.Fatal(s) } }\n").unwrap();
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

fn node(binding: &str, lang: &str) {
    let host = Temp::with(
        if lang == "js" {
            "destructure.mjs"
        } else {
            "destructure.ts"
        },
        &format!(
            "{binding}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s);\nkernel_forward(s); assert.equal(s.out, 23);\nkernel_backward(s); assert.deepEqual(s, before);\n"
        ),
    );
    native(
        Command::new("node")
            .arg("--experimental-strip-types")
            .arg(host.path()),
    );
}

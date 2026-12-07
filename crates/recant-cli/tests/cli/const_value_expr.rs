use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_value_expr_showcase.rc");

fn erased(text: &str) {
    for name in [
        "WIDE", "MASK", "MODE", "POINT", "TABLE", "RESULT", "guarded", "choose", "nested",
        "const fn",
    ] {
        assert!(!text.contains(name), "constant leaked: {name}\n{text}");
    }
}

fn native_binding(lang: &str, bindings: &str, expected: u32) {
    match lang {
        "c" | "rust" => {
            let body = if lang == "c" {
                format!(
                    "KernelState s = {{0}}; KernelState before = s; assert(kernel_forward(&s) == 0); assert(s.out == {expected}); assert(kernel_backward(&s) == 0); assert(memcmp(&s, &before, sizeof(s)) == 0);"
                )
            } else {
                format!(
                    "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, {expected}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
                )
            };
            let prefix = if lang == "c" {
                "#include <string.h>\n"
            } else {
                ""
            };
            compile_with_c_flags(
                lang,
                &format!("{prefix}{bindings}"),
                &body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
            );
        }
        "cpp" => {
            let header = Temp::with("value.hpp", bindings);
            let header = header.path().display();
            let source = Temp::with(
                "value.cpp",
                &format!(
                    "#include \"{header}\"\n#include <cassert>\nint main() {{ kernel::State s; auto before = s; assert(kernel::ok(kernel::forward(s))); assert(s.out == {expected}); assert(kernel::ok(kernel::backward(s))); assert(s == before); }}\n"
                ),
            );
            let binary = Temp::new("value-cpp");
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
        "python" => {
            let source = Temp::with(
                "value.py",
                &format!(
                    "{bindings}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.out == {expected}\nassert kernel_backward(s) is None\nassert s == before\n"
                ),
            );
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(source.path()),
            );
        }
        "js" | "ts" => {
            let ext = if lang == "js" { "mjs" } else { "ts" };
            let source = Temp::with(
                &format!("value.{ext}"),
                &format!(
                    "{bindings}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s); assert.equal(kernel_forward(s), undefined); assert.equal(s.out, {expected}); assert.equal(kernel_backward(s), undefined); assert.deepEqual(s, before);\n"
                ),
            );
            native(
                Command::new("node")
                    .arg("--experimental-strip-types")
                    .arg(source.path()),
            );
        }
        "go" => {
            let root = Temp::new("value-go");
            std::fs::create_dir(root.path()).unwrap();
            std::fs::write(root.path().join("go.mod"), "module host.test\n\ngo 1.20\n").unwrap();
            std::fs::write(root.path().join("kernel.go"), bindings).unwrap();
            std::fs::write(root.path().join("kernel_test.go"), format!("package kernel\nimport \"testing\"\nfunc TestValue(t *testing.T) {{ var s State; before := s; if !Forward(&s).Ok() || s.Out != {expected} {{ t.Fatal(s) }}; if !Backward(&s).Ok() || s != before {{ t.Fatal(s) }} }}\n")).unwrap();
            native(
                Command::new("go")
                    .args(["test", "./..."])
                    .current_dir(root.path())
                    .env("GOCACHE", crate::support::go_cache())
                    .env("GOPATH", root.path().join("gopath"))
                    .env("GOTMPDIR", root.path())
                    .env("GOWORK", "off")
                    .env("GOTOOLCHAIN", "local")
                    .env("GOFLAGS", ""),
            );
            std::fs::remove_dir_all(root.path()).unwrap();
        }
        _ => unreachable!(),
    }
}

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for lang in ["c", "cpp", "rust", "python", "go", "js", "ts"] {
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{lang}: {result:?}");
        erased(&result.out);
        native_binding(lang, &result.out, expected);
    }
}

#[test]
fn const_value_expr_showcase_engines_and_tools() {
    let file = Temp::with("const-value-expr.rc", SHOWCASE);
    engines(&file, 296);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "doc" {
            assert!(result.out.contains("const fn guarded"), "{result:?}");
        }
    }
}

#[test]
fn const_value_expr_imports_all_engines() {
    let library = Temp::with(
        "value-lib.rc",
        "edition \"2027\"\nconst FLAG: bool = true\nconst V: u32 = if FLAG { 7 } else { 9 }\nconst fn choose(n: u32) -> u32 { return match n { 0 => V, _ => 8 } }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = Temp::with(
        "value-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{name}\" as lib\nconst RESULT = if lib::FLAG {{ lib::choose(0) }} else {{ 0 }}\nout: u32\nfn main() {{ out += RESULT }}\n// run: [0] -> [7]\n"
        ),
    );
    engines(&source, 7);
}

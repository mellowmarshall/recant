use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_assert_showcase.rc");

fn bindings(path: &str, lang: &str) -> String {
    let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for erased in [
        "const assert",
        "const fn",
        "permutation",
        "small power",
        "untaken branch",
        "TABLE",
        "PERM",
    ] {
        assert!(!result.out.contains(erased), "{lang}: leaked {erased}");
    }
    result.out
}

#[test]
fn const_assert_showcase_seven_engines() {
    let file = Temp::with("const-assert.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let plain = "edition \"2027\"\nout: u32\nfn main() { out += 8 }\n";
    assert_eq!(
        recant_syntax::parse_checked(SHOWCASE).unwrap().unspanned(),
        recant_syntax::parse_checked(plain).unwrap().unspanned()
    );
    for lang in ["c", "rust"] {
        let generated = bindings(path, lang);
        let body = if lang == "c" {
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 8); assert(kernel_backward(&s) == 0); assert(s.out == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 8); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &generated,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
    let header = Temp::with("kernel.hpp", &bindings(path, "cpp"));
    let cpp = Temp::with(
        "kernel.cpp",
        &format!(
            "#include \"{}\"\n#include <cassert>\nint main() {{ kernel::State s; assert(kernel::ok(kernel::forward(s))); assert(s.out == 8); assert(kernel::ok(kernel::backward(s))); assert(s == kernel::State{{}}); }}\n",
            header.path().display()
        ),
    );
    let binary = Temp::new("cpp-host");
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
            .arg(cpp.path())
            .arg("-o")
            .arg(binary.path()),
    );
    native(&mut Command::new(binary.path()));
    let python = Temp::with(
        "kernel.py",
        &format!(
            "{}\ns = KernelState()\nassert kernel_forward(s) is None\nassert s.out == 8\nassert kernel_backward(s) is None\nassert s == KernelState()\n",
            bindings(path, "python")
        ),
    );
    native(
        Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(python.path()),
    );
    go(&bindings(path, "go"));
}

fn go(generated: &str) {
    let root = Temp::new("go-module");
    std::fs::create_dir(root.path()).unwrap();
    std::fs::write(root.path().join("go.mod"), "module host.test\n\ngo 1.20\n").unwrap();
    std::fs::write(root.path().join("kernel.go"), generated).unwrap();
    std::fs::write(root.path().join("kernel_test.go"), "package kernel\nimport \"testing\"\nfunc TestAssertionKernel(t *testing.T) { var s State; if !Forward(&s).Ok() || s.Out != 8 { t.Fatal(s) }; if !Backward(&s).Ok() || s != (State{}) { t.Fatal(s) } }\n").unwrap();
    let go = if Command::new("go")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        "go"
    } else {
        "/usr/local/go/bin/go"
    };
    for args in [
        ["vet", "./..."].as_slice(),
        ["test", "-race", "./..."].as_slice(),
    ] {
        native(
            Command::new(go)
                .args(args)
                .current_dir(root.path())
                .env("GOCACHE", crate::support::go_cache())
                .env("GOPATH", root.path().join("gopath"))
                .env("GOTMPDIR", root.path())
                .env("GOFLAGS", "")
                .env("GOWORK", "off")
                .env("GOTOOLCHAIN", "local"),
        );
    }
    std::fs::remove_dir_all(root.path()).unwrap();
}

#[test]
fn const_assert_format_doc_lint() {
    let file = Temp::with("const-assert-tools.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
        vec!["lint", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn const_assert_tool_failures() {
    let library = Temp::with(
        "assert-library.rc",
        "edition \"2027\"\nconst assert false, \"library invariant\"\n",
    );
    let file = Temp::with(
        "assert-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{}\"\nfn main() {{}}\n",
            library.path().file_name().unwrap().to_str().unwrap()
        ),
    );
    for args in [
        vec!["test", file.path().to_str().unwrap()],
        vec!["doc", file.path().to_str().unwrap(), "--json"],
        vec!["lint", file.path().to_str().unwrap(), "--json"],
        vec!["bindgen", file.path().to_str().unwrap(), "--lang", "c"],
    ] {
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(
            format!("{}{}", result.out, result.err)
                .contains("const assert failed: library invariant"),
            "{result:?}"
        );
    }
}

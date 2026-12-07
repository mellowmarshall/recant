use crate::bindgen_native::{case, compile_with_c_flags, native};
use crate::support::{Temp, csv, examples_dir, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;
use std::process::Command;

fn bindings(path: &str, lang: &str) -> String {
    let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    result.out
}

#[test]
fn expr_match_showcase_all_engines_and_tools() {
    let file = examples_dir().join("../ed2027/expr_match_showcase.rc");
    let path = file.to_str().unwrap();
    for args in [
        vec!["test", path, "--engine", "both"],
        vec!["fmt", "--check", path],
        vec!["lint", path],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let source = std::fs::read_to_string(&file).unwrap();
    let parsed = recant_syntax::contracts::parse(&source).unwrap();
    for (nonzero, want) in [(false, 95), (true, 32)] {
        let mut words = vec![0; parsed.program.vars.len()];
        let mut set = |key: &str, value| {
            let index = parsed
                .program
                .vars
                .iter()
                .position(|n| n.text == key)
                .unwrap();
            words[index] = value;
        };
        if nonzero {
            for (name, value) in [
                ("x", 5),
                ("a", 1),
                ("b", 2),
                ("wide__lo", 7),
                ("wide__hi", 1),
                ("narrow", 3),
                ("delta", u32::MAX),
                ("i", 1),
            ] {
                set(name, value);
            }
        }
        let memory = if nonzero { vec![0, 1] } else { vec![0, 0] };
        let profile_store = format!("{} m {}", csv(&words), csv(&memory));
        let profile = recant(&["profile", path, "--store", &profile_store, "--json"]);
        assert_eq!(profile.code, Exit::Ok, "{profile:?}");
        assert_eq!(profile.out.matches("\"burn\":0").count(), 2, "{profile:?}");
        let out = parsed
            .program
            .vars
            .iter()
            .position(|n| n.text == "out")
            .unwrap();
        for backward in [false, true] {
            words[out] = if backward { want } else { 0 };
            let store = format!("{} m {}", csv(&words), csv(&memory));
            let mut expected = words.clone();
            expected[out] = if backward { 0 } else { want };
            expected.extend(&memory);
            for engine in ["mir", "emu"] {
                let mut args = vec!["run", path, "--engine", engine, "--store", &store];
                if engine == "mir" {
                    args.extend(["--fuel", "4096", "--budget", "4096"]);
                }
                if backward {
                    args.push("--backward");
                }
                let result = recant(&args);
                assert_eq!(result.code, Exit::Ok, "{result:?}");
                assert_eq!(
                    recant_ast::runs::outcome(result.out.trim()).unwrap(),
                    Outcome::Ok(expected.clone())
                );
            }
        }
    }
    for lang in ["c", "rust", "cpp", "python", "go", "js", "ts"] {
        let generated = bindings(path, lang);
        let mut body = String::new();
        for (nonzero, want) in [(false, 95), (true, 32)] {
            let init = if nonzero {
                "s.x = 5; s.a = 1; s.b = 2; s.wide = 4294967303; s.narrow = 3; s.delta = -1; s.i = 1; s.arr[1] = 1;"
            } else {
                ""
            };
            let init = if lang == "rust" {
                init.replace("s.delta = -1", "s.delta = u32::MAX")
            } else {
                init.into()
            };
            body += &match lang {
                "c" => format!(
                    "{{ KernelState s = {{0}}; {init} KernelState before = s; assert(kernel_forward(&s) == 0 && s.out == {want}); assert(kernel_backward(&s) == 0 && memcmp(&s, &before, sizeof s) == 0); }}\n"
                ),
                "rust" => format!(
                    "{{ let mut s = KernelState::default(); {init} let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, {want}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before); }}\n"
                ),
                "cpp" => format!(
                    "{{ kernel::State s; {init} const auto before = s; assert(kernel::forward(s) == kernel::Stop::Ok && s.out == {want}); assert(kernel::backward(s) == kernel::Stop::Ok && s == before); }}\n"
                ),
                "python" => format!(
                    "s = KernelState()\n{init}\nbefore = deepcopy(s)\nkernel_forward(s)\nassert s.out == {want}\nkernel_backward(s)\nassert s == before\n"
                ),
                "go" => {
                    let mut init = init.to_owned();
                    for field in ["x", "a", "b", "wide", "narrow", "delta", "i", "arr"] {
                        let upper = field[..1].to_uppercase() + &field[1..];
                        init = init.replace(&format!("s.{field}"), &format!("s.{upper}"));
                    }
                    format!(
                        "{{ var s State; {init} before := s; if Forward(&s) != StopOk || s.Out != {want} {{ t.Fatal(s) }}; if Backward(&s) != StopOk || s != before {{ t.Fatal(s) }} }}\n"
                    )
                }
                _ => {
                    let init = init.replace("4294967303", "4294967303n");
                    format!(
                        "{{ const s = createKernelState(); {init} const before = structuredClone(s); kernel_forward(s); assert.equal(s.out, {want}); kernel_backward(s); assert.deepEqual(s, before); }}\n"
                    )
                }
            };
        }
        host(lang, &generated, &body);
    }
}

fn host(lang: &str, generated: &str, body: &str) {
    match lang {
        "c" | "rust" => compile_with_c_flags(
            lang,
            &format!(
                "{}\n{generated}",
                if lang == "c" {
                    "#include <string.h>"
                } else {
                    ""
                }
            ),
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        ),
        "cpp" => {
            let header = Temp::with("expr-match.hpp", generated);
            let source = Temp::with(
                "expr-match.cpp",
                &format!(
                    "#include <cassert>\n#include \"{}\"\nint main() {{ {body} }}",
                    header.path().display()
                ),
            );
            let binary = Temp::new("expr-match-host");
            native(
                Command::new("g++")
                    .args([
                        "-std=c++20",
                        "-Wall",
                        "-Wextra",
                        "-Werror",
                        "-fsanitize=undefined",
                        "-fno-sanitize-recover=undefined",
                    ])
                    .arg(source.path())
                    .arg("-o")
                    .arg(binary.path()),
            );
            native(&mut Command::new(binary.path()));
        }
        "python" => {
            let source = Temp::with(
                "expr-match.py",
                &format!("{generated}\nfrom copy import deepcopy\n{body}"),
            );
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(source.path()),
            );
        }
        "go" => {
            let dir = Temp::new("expr-match-go");
            std::fs::create_dir(dir.path()).unwrap();
            std::fs::write(dir.path().join("go.mod"), "module expr.test\ngo 1.20\n").unwrap();
            std::fs::write(dir.path().join("kernel.go"), generated).unwrap();
            std::fs::write(
                dir.path().join("kernel_test.go"),
                format!(
                    "package kernel\nimport \"testing\"\nfunc TestMatch(t *testing.T) {{ {body} }}"
                ),
            )
            .unwrap();
            for args in [["vet", "./..."].as_slice(), &["test", "-race", "./..."]] {
                native(
                    Command::new("go")
                        .args(args)
                        .current_dir(dir.path())
                        .env("GOCACHE", crate::support::go_cache())
                        .env("GOPATH", dir.path().join("gopath"))
                        .env("GOTMPDIR", dir.path())
                        .env("GOWORK", "off")
                        .env("GOTOOLCHAIN", "local")
                        .env("GOFLAGS", ""),
                );
            }
            std::fs::remove_dir_all(dir.path()).unwrap();
        }
        _ => {
            let ext = if lang == "js" { "mjs" } else { "ts" };
            let source = Temp::with(
                &format!("expr-match.{ext}"),
                &format!("{generated}\nimport assert from 'node:assert/strict';\n{body}"),
            );
            native(
                Command::new("node")
                    .arg("--experimental-strip-types")
                    .arg(source.path()),
            );
        }
    }
}

#[test]
fn expr_match_partial_and_bounds_stops_restore_native_state() {
    for (decls, expression, input) in [
        ("a: u32\nb: u32", "a / b", vec![7, 0, 11]),
        ("a: i32\nb: i32", "a /$ b", vec![0x8000_0000, u32::MAX, 11]),
        ("a: u32\nb: u32", "arr[a] + b", vec![2, 1, 11]),
    ] {
        let array_decl = if expression.starts_with("arr") {
            "arr: [u32; 2]"
        } else {
            ""
        };
        let source = format!(
            "edition \"2027\"\n{decls}\nout: u32\n{array_decl}\nfn main() {{ out += 1; match {expression} {{ _ => {{ out += 2 }} }}; out += 4 }}"
        );
        let parsed = recant_syntax::parse_checked(&source).unwrap();
        let file = Temp::with("expr-match-stop.rc", &source);
        let path = file.path().to_str().unwrap();
        let mut words = input.clone();
        words.resize(parsed.vars.len(), 0);
        let store = if array_decl.is_empty() {
            csv(&words)
        } else {
            format!("{} m 13,17", csv(&words))
        };
        for engine in ["mir", "emu"] {
            for backward in [false, true] {
                let mut args = vec!["run", path, "--engine", engine, "--store", &store];
                if backward {
                    args.push("--backward");
                }
                let result = recant(&args);
                assert_eq!(result.code, Exit::Stop, "{expression}: {result:?}");
                assert!(result.out.contains("SAssert"), "{result:?}");
            }
        }
        for lang in ["c", "rust"] {
            let mut body = String::new();
            let mut input = input.clone();
            let mut fields = vec!["a".to_owned(), "b".to_owned(), "out".to_owned()];
            if !array_decl.is_empty() {
                input.extend([13, 17]);
                fields.extend(["arr[0]".to_owned(), "arr[1]".to_owned()]);
            }
            for backward in [false, true] {
                body += &case(
                    lang,
                    &fields,
                    &input,
                    &Outcome::Stop("SAssert".into()),
                    backward,
                );
            }
            host(lang, &bindings(path, lang), &body);
        }
    }
}

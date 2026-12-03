use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
use recant_syntax::runs::{Outcome, outcome};
use std::process::Command;

pub(super) fn native(command: &mut Command) {
    recant_meter::charge(recant_meter::Unit::Child, 1);
    let result = command.output().expect("native tool available");
    assert!(
        result.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

pub(super) fn golden(file: &str, words: &[u32], backward: bool, fuel: u32, budget: u32) -> Outcome {
    let store = csv(words);
    let fuel = fuel.to_string();
    let budget = budget.to_string();
    let mut args = vec!["run", file, "--engine", "emu", "--store", &store];
    if backward {
        args.push("--backward");
    }
    let emu = recant(&args);
    assert!(matches!(emu.code, Exit::Ok | Exit::Stop), "{emu:?}");
    let expected = outcome(emu.out.trim()).expect("emulator outcome");
    let engine = args.iter().position(|a| *a == "emu").expect("engine");
    args[engine] = "mir";
    args.extend(["--fuel", &fuel, "--budget", &budget]);
    let mir = recant(&args);
    assert_eq!(
        outcome(mir.out.trim()).expect("MIR outcome"),
        expected,
        "{file}: {mir:?}"
    );
    expected
}

pub(super) fn case(
    lang: &str,
    paths: &[String],
    words: &[u32],
    expected: &Outcome,
    backward: bool,
) -> String {
    assert_eq!(paths.len(), words.len());
    let rust = lang == "rust";
    let mut text = if rust {
        "{ let mut s = KernelState::default();\n".to_string()
    } else {
        "{ KernelState s = {0};\n".to_string()
    };
    for (path, w) in paths.iter().zip(words) {
        text += &format!("s.{path} = {w}{};\n", if rust { "u32" } else { "u" });
    }
    let dir = if backward { "backward" } else { "forward" };
    if rust {
        text += "let before = s.clone();\n";
        text += &format!("let status = kernel_{dir}(&mut s);\n");
    } else {
        text += &format!("int status = kernel_{dir}(&s);\n");
    }
    let want = match expected {
        Outcome::Ok(ws) => {
            text += if rust {
                "assert_eq!(status, Ok(()));\n"
            } else {
                "assert(status == 0);\n"
            };
            ws
        }
        Outcome::Stop(stop) => {
            let code = match stop.as_str() {
                "SAssert" => 1,
                "SMem" => 2,
                "SHorizon" => 3,
                "SParked" => 4,
                "SNull" => 5,
                "SCheck" => 6,
                _ => panic!("unsupported expected stop {stop}"),
            };
            text += &if rust {
                format!("assert_eq!(status, Err(RecantStop::{stop}));\nassert_eq!(s, before);\n")
            } else {
                format!("assert(status == {code});\n")
            };
            words
        }
    };
    if rust && matches!(expected, Outcome::Ok(_)) {
        text += "let _ = before;\n";
    }
    for (path, w) in paths.iter().zip(want) {
        text += &if rust {
            format!("assert_eq!(s.{path}, {w}u32);\n")
        } else {
            format!("assert(s.{path} == {w}u);\n")
        };
    }
    text + "}\n"
}

pub(super) fn compile(lang: &str, bindings: &str, body: &str) {
    compile_with_c_flags(lang, bindings, body, &[]);
}

pub(super) fn compile_with_c_flags(lang: &str, bindings: &str, body: &str, c_flags: &[&str]) {
    let binary = Temp::new("bindgen-native");
    if lang == "c" {
        let header = Temp::with("bindings.h", bindings);
        let source = Temp::with(
            "host.c",
            &format!(
                "#include <assert.h>\n#include \"{}\"\nint main(void) {{\n{body}return 0;\n}}\n",
                header.path().display()
            ),
        );
        native(
            Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
                .args(c_flags)
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    } else {
        let source = Temp::with(
            "host.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{\n{body}}}\n"),
        );
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2024",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "bindgen_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    }
    native(&mut Command::new(binary.path()));
}

#[test]
fn bindgen_checks_arithmetic_and_reverses_both_native_languages() {
    let file = Temp::with(
        "native-arithmetic.rc",
        "a b y out\nprocedure main
       out += ((a /$ b) + (a %$ b)) >>$ y",
    );
    let path = file.path().to_str().unwrap();
    let paths = ["a", "b", "y", "out"].map(str::to_string);
    for lang in ["c", "rust"] {
        let bind = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bind.code, Exit::Ok, "{bind:?}");
        let mut body = String::new();
        for start in [
            [7, 2, 0, 9],
            [(-7i32) as u32, 3, 32, 7],
            [7, (-3i32) as u32, 1, 3],
            [0, 0, 1, 71],
            [0x8000_0000, u32::MAX, 0, 61],
        ] {
            let expected = golden(path, &start, false, 100, 100);
            body += &case(lang, &paths, &start, &expected, false);
            match &expected {
                Outcome::Ok(words) => {
                    body += &case(lang, &paths, words, &Outcome::Ok(start.to_vec()), true)
                }
                Outcome::Stop(_) => body += &case(lang, &paths, &start, &expected, true),
            }
        }
        compile(lang, &bind.out, &body);
    }
}

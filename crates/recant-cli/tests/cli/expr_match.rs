use crate::support::{Temp, csv, examples_dir, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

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
}

#[test]
fn expr_match_partial_and_bounds_stops_on_both_engines() {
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
    }
}

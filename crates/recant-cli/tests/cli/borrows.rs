use crate::bindgen_native::{compile_with_c_flags, golden};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_syntax::runs::{Outcome, runs};

const SOURCE: &str = include_str!("../fixtures/shared_borrows.rc");

#[test]
fn shared_borrow_program_passes_the_toolchain_and_native_round_trips() {
    let fixture = Temp::with("shared-borrows.rc", SOURCE);
    let path = fixture.path().to_str().unwrap();
    for args in [
        vec!["check", path, "--json"],
        vec!["test", "--engine", "both", path],
        vec![
            "fuzz",
            path,
            "--engine",
            "both",
            "--iterations",
            "64",
            "--seed",
            "1161",
        ],
        vec!["lint", path],
        vec!["cost", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let doc = recant(&["doc", path, "--json"]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    assert!(
        doc.out.contains("square(&u32 a, &u32 b, &mut u32 total)"),
        "{doc:?}"
    );
    assert!(
        doc.out
            .contains("enum_sum(&enum Label a, &enum Label b, &mut u32 total)"),
        "{doc:?}"
    );

    for run in runs(SOURCE).unwrap() {
        let end = golden(path, &run.start, false, run.fuel, run.budget);
        assert_eq!(end, run.want);
        let Outcome::Ok(words) = end else {
            panic!("expected a complete run")
        };
        assert_eq!(
            golden(path, &words, true, run.fuel, run.budget),
            Outcome::Ok(run.start)
        );
    }

    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let rust = lang == "rust";
        let mut body = if rust {
            "let mut s = KernelState::default();\n".to_string()
        } else {
            "KernelState s = {0};\n".to_string()
        };
        for (field, value) in [
            ("g", 3u64),
            ("out", 5),
            ("pair.a", 4),
            ("pair.b", 6),
            ("label.tag", 1),
            ("label.p0", 7),
            ("word", 0x1_ffff_ffff),
            ("table[0]", 3),
            ("table[1]", 12),
        ] {
            let suffix = if !rust && field == "word" { "ULL" } else { "" };
            body.push_str(&format!("s.{field} = {value}{suffix};\n"));
        }
        for (dir, out, a, b, wide) in [
            ("forward", 34, 5, 8, 0x3_ffff_fffeu64),
            ("backward", 5, 4, 6, 0),
        ] {
            if rust {
                body.push_str(&format!("assert_eq!(kernel_{dir}(&mut s), Ok(()));\n"));
            } else {
                body.push_str(&format!("assert(kernel_{dir}(&s) == 0);\n"));
            }
            for (field, value) in [
                ("g", 3),
                ("out", out),
                ("pair.a", a),
                ("pair.b", b),
                ("wide_out", wide),
                ("word", 0x1_ffff_ffff),
                ("table[0]", 3),
                ("table[1]", 12),
                ("label.tag", 1),
                ("label.p0", 7),
            ] {
                if rust {
                    body.push_str(&format!("assert_eq!(s.{field}, {value});\n"));
                } else {
                    body.push_str(&format!("assert(s.{field} == {value}ULL);\n"));
                }
            }
        }
        compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn check_json_reports_borrowed_slot_diagnostics() {
    for (src, code) in [
        (
            "x\nprocedure r(&a) skip\nprocedure main parkz x; uncall r(&x); wakez x",
            "R-CHG-001",
        ),
        (
            "x\nprocedure r(&a) a += 1\nprocedure main call r(&x)",
            "R-CHG-009",
        ),
        (
            "x\nprocedure r(&a, &mut b) skip\nprocedure main call r(&x, &mut x)",
            "R-CHG-010",
        ),
    ] {
        let fixture = Temp::with("borrow-diagnostic.rc", src);
        let result = recant(&["check", fixture.path().to_str().unwrap(), "--json"]);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        assert!(result.out.contains(code), "{result:?}");
    }
}

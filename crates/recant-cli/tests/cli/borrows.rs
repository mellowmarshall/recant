use crate::bindgen_native::golden;
use crate::support::{Temp, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;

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

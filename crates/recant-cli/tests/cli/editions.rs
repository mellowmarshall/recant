use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const EXAMPLE: &str = include_str!("../../../../spec/lang/examples/scoped/loop_inductive.rc");
const HEADER: &str = "edition \"2026\"\n";

#[test]
fn editions_lists_the_default_and_all_supported_editions() {
    let output = recant(&["editions"]);
    assert_eq!((output.code, output.err.as_str()), (Exit::Ok, ""));
    assert_eq!(
        output.out,
        "Default edition: 2026\n2026  supported\n     The first Recant edition.\n2027  supported\n     Brace-delimited syntax with fn, cant, recant, and optional semicolons.\n"
    );
    let json = recant(&["editions", "--json"]);
    assert_eq!((json.code, json.err.as_str()), (Exit::Ok, ""));
    assert_eq!(
        json.out,
        "{\n  \"default\": \"2026\",\n  \"editions\": [\n    {\"name\":\"2026\",\"status\":\"supported\",\"summary\":\"The first Recant edition.\"},\n    {\"name\":\"2027\",\"status\":\"supported\",\"summary\":\"Brace-delimited syntax with fn, cant, recant, and optional semicolons.\"}\n  ]\n}\n"
    );
    for args in [
        &["editions", "--json", "--json"][..],
        &["editions", "file.rc"],
    ] {
        assert_eq!(recant(args).code, Exit::Usage, "{args:?}");
    }
}

#[test]
fn laws_lists_l12_as_enforced_and_has_no_planned_laws() {
    let output = recant(&["laws"]);
    assert_eq!((output.code, output.err.as_str()), (Exit::Ok, ""));
    assert!(output.out.contains("L12  enforced  Edition stability\n"));
    for (status, count) in [("enforced", 7), ("partial", 5), ("planned", 0)] {
        let rows = output
            .out
            .lines()
            .filter(|line| line.starts_with('L') && line.split_whitespace().nth(1) == Some(status));
        assert_eq!(rows.count(), count, "{status}");
    }
}

#[test]
fn check_reports_unsupported_editions_and_l12() {
    let source = EXAMPLE.replacen("\"2026\"", "\"2099\"", 1);
    let file = Temp::with("unknown-edition.rc", &source);
    let path = file.path().to_str().unwrap();
    let literal_at = source.find("\"2099\"").unwrap();
    let line = source[..literal_at].lines().count();
    let human = recant(&["check", path]);
    assert_eq!(human.code, Exit::Diagnostics);
    assert!(
        human
            .err
            .contains(&format!(":{line}:9: R-EDT-001 unknown-edition"))
    );

    let json = recant(&["check", path, "--json"]);
    assert_eq!((json.code, json.err.as_str()), (Exit::Diagnostics, ""));
    assert!(json.out.contains("\"code\":\"R-EDT-001\""));
    assert!(json.out.contains(&format!(
        "\"span\":{{\"start\":{literal_at},\"end\":{}}},\"line\":{line},\"column\":9,\"expected\":[\"2026\",\"2027\"]",
        literal_at + 6
    )), "{}", json.out);
    assert!(json.out.contains("\"laws\":[\"L12\"]"));

    let gate = recant(&["check", path, "--prove", "--json"]);
    assert_eq!(gate.code, Exit::Diagnostics);
    assert!(
        gate.out.contains(
            "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]"
        )
    );
    assert!(gate.out.contains("\"proofs\":null"));
}

#[test]
fn edition_does_not_change_the_example_build_or_runs() {
    let plain_source = EXAMPLE.replacen(HEADER, "", 1);
    assert_ne!(plain_source, EXAMPLE);
    let plain = Temp::with("plain.rc", &plain_source);
    let annotated = Temp::with("edition.rc", EXAMPLE);
    let (plain, annotated) = (
        plain.path().to_str().unwrap(),
        annotated.path().to_str().unwrap(),
    );
    for path in [plain, annotated] {
        let check = recant(&["check", path, "--json"]);
        assert_eq!(
            (check.code, check.out.as_str(), check.err.as_str()),
            (Exit::Ok, "[]\n", ""),
            "{check:?}"
        );
        let run = recant(&["test", path]);
        assert_eq!(run.code, Exit::Ok, "{run:?}");
    }
    for command in ["mir", "build"] {
        let output = |path| {
            if command == "build" {
                recant(&[command, path, "--msize", "8"])
            } else {
                recant(&[command, path])
            }
        };
        let explicit = output(annotated);
        let omitted = output(plain);
        assert_eq!(explicit.code, Exit::Ok, "{explicit:?}");
        assert_eq!(omitted.code, Exit::Ok, "{omitted:?}");
        assert_eq!(explicit.out, omitted.out, "{command}");
    }
}

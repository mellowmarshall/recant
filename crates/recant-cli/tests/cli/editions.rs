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
        "Default edition: 2026\n2026  supported\n     The first Recant edition.\n2027  supported\n     Brace-delimited syntax with fn, cant, recant, and optional semicolons.\n2028  supported\n     Spatial reversible systems edition extending 2027 with regions, bounded Kahn-reversible channels, and Law L13.\n"
    );
    let json = recant(&["editions", "--json"]);
    assert_eq!((json.code, json.err.as_str()), (Exit::Ok, ""));
    assert_eq!(
        json.out,
        "{\n  \"default\": \"2026\",\n  \"editions\": [\n    {\"name\":\"2026\",\"status\":\"supported\",\"summary\":\"The first Recant edition.\"},\n    {\"name\":\"2027\",\"status\":\"supported\",\"summary\":\"Brace-delimited syntax with fn, cant, recant, and optional semicolons.\"},\n    {\"name\":\"2028\",\"status\":\"supported\",\"summary\":\"Spatial reversible systems edition extending 2027 with regions, bounded Kahn-reversible channels, and Law L13.\"}\n  ]\n}\n"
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
    for (status, count) in [("enforced", 8), ("partial", 5), ("planned", 0)] {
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
        "\"span\":{{\"start\":{literal_at},\"end\":{}}},\"line\":{line},\"column\":9,\"expected\":[\"2026\",\"2027\",\"2028\"]",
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

#[test]
fn spatial_examples_restore_the_entire_store_or_stop_at_the_declared_horizon() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2028");
    let result = recant(&[
        "test",
        root.to_str().unwrap(),
        "--engine",
        "both",
        "--zero-burn",
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for name in [
        "pipeline_2stage",
        "fft_islands",
        "hetero_links",
        "commit_horizon",
    ] {
        assert!(result.out.contains(&format!("{name}.rc")), "{result:?}");
    }
}

#[test]
fn spatial_local_value_reaches_the_consumer() {
    let file = Temp::with(
        "local.rc",
        r#"edition "2028"
region A {
    x: u32
    out: u32
    fn put() {
        with { let x: u32 = 5 } do { out ^= x }
        send q, out
    }
}
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }"#,
    );
    for engine in ["mir", "emu"] {
        let result = recant(&["run", file.path().to_str().unwrap(), "--engine", engine]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.trim(), "[0, 0, 5, 0, 0, 0, 0, 0]");
    }
}

#[test]
fn spatial_method_receipts_retain_each_committed_word() {
    let file = Temp::with(
        "receipts.rc",
        r#"edition "2028"
struct Runner { value: u32 }
r: Runner
impl Runner {
    fn flush() needs(Horizon) { cant B::flush() }
    fn step(&mut self) needs(Horizon) {
        self.value += 1
        cant A::put(self.value)
        cant Runner::flush()
    }
}
region A { fn put(x: u32) { send q, x } }
region B { fn flush() needs(Horizon) { commit q } }
channel q: Stream<u32, 1> from A to B
fn main() needs(Horizon) { cant r.step(); cant r.step(); cant r.step() }"#,
    );
    for engine in ["mir", "emu"] {
        let result = recant(&["run", file.path().to_str().unwrap(), "--engine", engine]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(
            result.out.trim(),
            "[0, 0, 0, 0, 3, 0, 0, 1, 1, 1] out [1, 1, 1]"
        );
    }
}

#[test]
fn spatial_const_parameters_reach_the_consumer() {
    for producer in [
        r#"region A {
    N: u32
    out: u32
    fn add<const N: u32>() { out += N }
    fn put() { cant add::<5>(); send q, out }
}"#,
        r#"struct Boxed<const N: u32> { v: u32 }
impl<const N: u32> Boxed<N> {
    fn push(&mut self) { self.v += N; send q, self.v }
}
region A { N: u32; s: Boxed<5>; fn put() { cant s.push() } }"#,
    ] {
        let source = format!(
            r#"edition "2028"
{producer}
region B {{ y: u32; fn take() {{ recv q, y }} }}
channel q: Stream<u32, 1> from A to B
fn main() {{ cant A::put(); cant B::take() }}"#
        );
        let file = Temp::with("const-shadow.rc", &source);
        for engine in ["mir", "emu"] {
            let result = recant(&["run", file.path().to_str().unwrap(), "--engine", engine]);
            assert_eq!(result.code, Exit::Ok, "{engine} {producer}\n{result:?}");
            assert_eq!(
                result.out.trim(),
                "[0, 0, 5, 0, 0, 0, 0]",
                "{engine} {producer}"
            );
        }
    }
}

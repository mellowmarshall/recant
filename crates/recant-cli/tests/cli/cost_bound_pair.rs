use crate::cost::root;
use crate::cost_loops::fixture;
use crate::support::recant;
use recant_cli::exit::Exit;

const MESSAGE: &str = "3,5,7,11,13,17,19,23,29,31,37,41";

fn path(name: &str) -> String {
    let id = format!("crates/recant-cli/tests/cost/{name}.rc");
    root().join(id).to_str().unwrap().to_string()
}

fn steps(name: &str, len: u32) -> u64 {
    let store = format!("{len},0,0,0,0,0 m {MESSAGE}");
    let args = [
        "run",
        &path(name),
        "--engine",
        "emu",
        "--json",
        "--store",
        &store,
    ];
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{name} {len}: {result:?}");
    let (_, rest) = result.out.split_once("\"steps\":").expect("steps");
    let digits = rest.split(|c: char| !c.is_ascii_digit()).next().unwrap();
    digits.parse().expect("a count")
}

#[test]
fn a_constant_loop_bound_runs_as_fast_as_a_run_time_bound() {
    for engine in ["both", "native"] {
        for opt in [false, true] {
            let mut args = vec![
                "test".to_string(),
                path("bound_const"),
                path("bound_runtime"),
            ];
            args.extend(["--engine".into(), engine.into()]);
            if opt {
                args.push("--opt".into());
            }
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
        }
    }
    for (len, trips) in [(48, 3), (33, 3), (20, 2), (0, 0)] {
        let (constant, run_time) = (steps("bound_const", len), steps("bound_runtime", len));
        assert!(
            constant * 100 <= run_time * 101 + 4000 * (3 - trips),
            "{len}: {constant} against {run_time}"
        );
    }
}

#[test]
fn a_constant_loop_bound_is_a_literal_with_a_tight_worst_case() {
    let mir = recant(&["mir", &path("bound_const")]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(mir.out.contains("== 3)"), "{}", mir.out);
    assert!(!mir.out.contains(" / "), "{}", mir.out);
    let data = |name| fixture(name).costs.main.map(|e| e.0[0]);
    assert_eq!(data("bound_const"), Ok(32));
    assert!(data("bound_runtime").is_ok_and(|d| d >= 1 << 32));
}

#[test]
fn a_constant_division_by_zero_still_stops_on_every_engine_both_ways() {
    let source = "edition \"2027\"\nout: u32\nfn f<const N: u32>(x: &mut u32) { x ^= 7 / (N - 4) }\nfn main() { cant f::<4>(&mut out) }\n";
    let file = crate::support::Temp::with("constant-division.rc", source);
    let file = file.path().to_str().unwrap();
    let mir = recant(&["mir", file]);
    assert!(mir.out.contains("^= (7 / (4 - 4))"), "{mir:?}");
    for engine in ["mir", "emu", "native"] {
        for back in [&[][..], &["--backward"][..]] {
            let mut args = vec!["run", file, "--engine", engine, "--store", "0"];
            args.extend(back);
            let result = recant(&args);
            assert_eq!(
                result.out.trim(),
                "stop SAssert",
                "{engine} {back:?}: {result:?}"
            );
        }
    }
}

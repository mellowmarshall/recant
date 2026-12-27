use crate::support::{Ran, Temp, example, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;

fn fuzz(path: &str, extra: &[&str]) -> Ran {
    let mut args = vec![
        "fuzz",
        path,
        "--seed",
        "42",
        "--iterations",
        "64",
        "--engine",
        "both",
    ];
    args.extend_from_slice(extra);
    recant(&args)
}

fn count(output: &str, key: &str) -> u64 {
    output
        .split(&format!("\"{key}\":"))
        .nth(1)
        .expect("key")
        .split([',', '}'])
        .next()
        .expect("value")
        .parse()
        .expect("integer")
}

fn run_line(output: &str) -> &str {
    output
        .split("\"run_line\":\"")
        .nth(1)
        .expect("run line")
        .split('"')
        .next()
        .expect("line")
}

#[test]
fn fuzz_real_scoped_kernels_both_engines_and_reproducible_json() {
    for name in ["with_feistel.rc", "chacha_qr_proc.rc", "secret_arx_mac.rc"] {
        let path = examples_dir().join("scoped").join(name);
        let p = path.to_str().expect("path");
        let first = fuzz(p, &["--json"]);
        assert_eq!(first.code, Exit::Ok, "{name}: {first:?}");
        assert_eq!(first.err, "", "{name}: {first:?}");
        assert!(first.out.contains("\"passed\":true"), "{first:?}");
        assert!(first.out.contains("\"seed\":42"), "{first:?}");
        assert!(first.out.contains("\"engine\":\"both\""), "{first:?}");
        assert_eq!(count(&first.out, "checked"), 64);
        assert_eq!(count(&first.out, "skipped_requires"), 0);
        assert_eq!(first, fuzz(p, &["--json"]), "{name}");
    }
}

#[test]
fn fuzz_broken_ensures_shrinks_and_replays_a_real_quarter_round() {
    let src = example("scoped/chacha_qr_proc.rc").replace(
        "procedure main\n",
        "procedure main\n  ensures old(a0) < 7\n",
    );
    let file = Temp::with("fuzz-ensures.rc", &src);
    let path = file.path().to_str().expect("path");
    let failed = fuzz(path, &["--json"]);
    assert_eq!(failed.code, Exit::Diagnostics, "{failed:?}");
    assert!(
        failed.out.contains("\"property\":\"ensures\""),
        "{failed:?}"
    );
    assert!(
        failed
            .out
            .contains("\"shrunk_input\":[7, 0, 0, 0, 0, 0, 0, 0, 0]"),
        "{failed:?}"
    );
    assert_eq!(failed, fuzz(path, &["--json"]));
    let vector = runs(run_line(&failed.out))
        .expect("valid run line")
        .remove(0);
    assert_eq!(vector.start, [7, 0, 0, 0, 0, 0, 0, 0, 0]);
    for engine in ["mir", "emu"] {
        let r = recant(&[
            "run",
            path,
            "--engine",
            engine,
            "--store",
            &format!("{:?}", vector.start),
        ]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert_eq!(r.out.trim(), vector.want.to_string());
    }
    let human = fuzz(path, &[]);
    assert!(human.out.contains("FAIL seed=42"), "{human:?}");
    assert!(human.out.contains("ensures:"), "{human:?}");
    assert!(human.out.contains("// run: [7,"), "{human:?}");
}

#[test]
fn fuzz_runtime_assertion_shrinks_and_names_both_stop_codes() {
    let mut src = example("scoped/chacha_qr_proc.rc");
    src.push_str(";\n  if a0 == 0 then skip else skip fi a0 < 7\n");
    let file = Temp::with("fuzz-assert.rc", &src);
    let path = file.path().to_str().expect("path");
    let failed = fuzz(path, &["--json"]);
    assert_eq!(failed.code, Exit::Diagnostics, "{failed:?}");
    assert!(failed.out.contains("\"property\":\"stop\""), "{failed:?}");
    assert!(failed.out.contains("SAssert"), "{failed:?}");
    assert!(failed.out.contains("TCome"), "{failed:?}");
    let vector = runs(run_line(&failed.out))
        .expect("valid run line")
        .remove(0);
    assert_eq!(vector.start, [1, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(vector.want, Outcome::Stop("SAssert".into()));
    for engine in ["mir", "emu"] {
        let r = recant(&[
            "run",
            path,
            "--engine",
            engine,
            "--store",
            &format!("{:?}", vector.start),
        ]);
        assert_eq!(r.code, Exit::Stop, "{r:?}");
        assert_eq!(r.out.trim(), "stop SAssert");
    }
}

#[test]
fn fuzz_requires_filter_and_unsatisfiable_attempt_cap() {
    let src = example("scoped/chacha_qr_proc.rc").replace(
        "procedure main\n",
        "procedure main\n  requires a0 <= 8\n  ensures old(a0) <= 8\n",
    );
    let file = Temp::with("fuzz-requires.rc", &src);
    let first = fuzz(file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(first.code, Exit::Ok, "{first:?}");
    assert_eq!(count(&first.out, "checked"), 64);
    assert!(count(&first.out, "skipped_requires") > 0, "{first:?}");
    let src = src.replace("requires a0 <= 8", "requires a0 < 0");
    let none = Temp::with("fuzz-unsatisfiable.rc", &src);
    let r = fuzz(none.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert_eq!(count(&r.out, "checked"), 0);
    assert_eq!(count(&r.out, "skipped_requires"), 64 * 128 + 1024);
    assert!(r.out.contains("requires_exhausted"), "{r:?}");
}

#[test]
fn fuzz_memory_ensures_and_old_array_elements() {
    let src = example("scoped/with_feistel.rc").replace(
        "ensures keys[0] == old(keys[0])",
        "ensures keys[0] == old(keys[0]) + 1",
    );
    let file = Temp::with("fuzz-array-ensures.rc", &src);
    let r = fuzz(file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("\"property\":\"ensures\""), "{r:?}");
    let vector = runs(run_line(&r.out)).expect("valid memory run").remove(0);
    assert!(vector.start.iter().all(|w| *w == 0));
    assert!(run_line(&r.out).contains(" m [0, 0, 0, 0]"));
    let src = src.replace(
        "ensures keys[0] == old(keys[0]) + 1",
        "requires keys[0] <= 8\n  ensures keys[0] == old(keys[0])",
    );
    let file = Temp::with("fuzz-array-requires.rc", &src);
    let r = fuzz(file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(count(&r.out, "skipped_requires") > 0);
}

#[test]
fn fuzz_usage_defaults_single_engines_and_step_bound() {
    let path = examples_dir().join("scoped/chacha_qr_proc.rc");
    let path = path.to_str().expect("path");
    let r = recant(&["fuzz", path, "--engine", "mir", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(count(&r.out, "iterations"), 256);
    assert_eq!(count(&r.out, "seed"), 0x5245_4341_4e54_0001);
    for engine in ["mir", "emu"] {
        let r = recant(&[
            "fuzz",
            path,
            "--engine",
            engine,
            "--iterations",
            "4",
            "--json",
        ]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let r = recant(&[
            "fuzz",
            path,
            "--engine",
            engine,
            "--max-steps",
            "1",
            "--json",
        ]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        assert!(r.out.contains("\"property\":\"stop\""), "{r:?}");
    }
    for extra in [
        vec!["--iterations", "0"],
        vec!["--engine", "jit"],
        vec!["--json", "--json"],
        vec!["--seed", "1", "--seed", "2"],
    ] {
        let mut args = vec!["fuzz", path];
        args.extend(extra);
        let r = recant(&args);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
    }
}

#[test]
fn fuzz_executed_and_unexecuted_horizons_and_park_flags() {
    for (name, requires) in [
        ("burn.rc", "requires b == 0"),
        ("park_wake.rc", "requires c == 0"),
        ("call_park.rc", "requires c == 0"),
    ] {
        let src = example(&format!("memory/{name}")).replace(
            "procedure main\n",
            &format!("procedure main\n  {requires}\n"),
        );
        let file = Temp::with(&format!("fuzz-{name}"), &src);
        let path = file.path().to_str().expect("path");
        let r = recant(&["fuzz", path, "--iterations", "8", "--seed", "42", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{name}: {r:?}");
        assert_eq!(count(&r.out, "checked"), 8);
    }
    let src = example("memory/park_wake.rc")
        .replace("  wake b;\n  wakez c", "  skip")
        .replace("procedure main\n", "procedure main\n  requires c == 0\n");
    let file = Temp::with("fuzz-end-parked.rc", &src);
    let r = recant(&[
        "fuzz",
        file.path().to_str().expect("path"),
        "--iterations",
        "8",
        "--seed",
        "42",
        "--json",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-CHG-008"), "{r:?}");
}

#[test]
fn fuzz_raw_memory_contracts_and_bounded_nested_execution() {
    let src = example("memory/memory_xor.rc").replace(
        "procedure main\n",
        "procedure main\n  requires m[0] <= 8\n  ensures m[0] <= 8\n",
    );
    let file = Temp::with("fuzz-raw-memory.rc", &src);
    let r = fuzz(file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(count(&r.out, "skipped_requires") > 0);
    let src = example("sum_loop.rc")
        .replace("procedure main\n", "procedure main\n  requires x0 == 0\n")
        .replace("until x0 == x2", "until 0");
    let file = Temp::with("fuzz-unbounded-loop.rc", &src);
    for engine in ["mir", "emu", "both"] {
        let r = recant(&[
            "fuzz",
            file.path().to_str().expect("path"),
            "--engine",
            engine,
            "--max-steps",
            "20",
            "--json",
        ]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        assert!(r.out.contains("\"property\":\"stop\""), "{r:?}");
        assert!(r.out.contains("max_steps"), "{r:?}");
        assert!(r.out.contains("recant fuzz"), "{r:?}");
    }
    let chacha_path = examples_dir().join("scoped/chacha_qr_proc.rc");
    let chacha_limit = recant(&[
        "fuzz",
        chacha_path.to_str().expect("path"),
        "--engine",
        "both",
        "--max-steps",
        "50",
        "--seed",
        "42",
        "--iterations",
        "4",
        "--json",
    ]);
    assert_eq!(chacha_limit.code, Exit::Diagnostics, "{chacha_limit:?}");
    assert!(
        chacha_limit.out.contains("\"property\":\"stop\""),
        "{chacha_limit:?}"
    );
    assert!(
        chacha_limit.out.contains("\"run_line\":\"recant fuzz "),
        "{chacha_limit:?}"
    );
    let src = example("sum_loop.rc")
        .replace(
            "procedure unused\n  skip",
            "procedure unused\n  call unused",
        )
        .replace("procedure main\n", "procedure main\n  call unused;\n");
    let file = Temp::with("fuzz-recursive-entry.rc", &src);
    for (engine, want) in [("mir", "SFuel"), ("emu", "TMem"), ("both", "TMem")] {
        let r = recant(&[
            "fuzz",
            file.path().to_str().expect("path"),
            "--engine",
            engine,
            "--max-steps",
            "100000",
            "--json",
        ]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        assert!(r.out.contains("\"property\":\"stop\""), "{r:?}");
        assert!(r.out.contains(want), "{r:?}");
        assert!(r.out.contains("\"run_line\":\"recant fuzz "), "{r:?}");
    }
    let burn_stop = "a\nb\nprocedure main\n  burn a;\n  if b == 0 then\n    b += 1\n  else\n    skip\n  fi b == 0\n";
    let burn_file = Temp::with("fuzz-burn-stop.rc", burn_stop);
    let r = fuzz(burn_file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("\"property\":\"stop\""), "{r:?}");
    assert!(!r.out.contains("with horizon"), "{r:?}");
    let run_line = r
        .out
        .split("\"run_line\":\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("run_line");
    let replay_src = format!("{run_line}\n{burn_stop}");
    let replay_file = Temp::with("fuzz-burn-stop-replay.rc", &replay_src);
    let t = recant(&["test", replay_file.path().to_str().expect("path")]);
    assert_eq!(t.code, Exit::Ok, "{t:?}");

    let unused_arr = "x\narray a[2]\nprocedure main\n  ensures x == 0\n  x += 1\n";
    let arr_file = Temp::with("fuzz-unused-arr.rc", unused_arr);
    let r = fuzz(arr_file.path().to_str().expect("path"), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.contains("\"property\":\"ensures\""), "{r:?}");
    let run_line = r
        .out
        .split("\"run_line\":\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("run_line");
    assert!(!run_line.contains(" m ["), "{run_line}");
    let replay_src = format!("{run_line}\n{unused_arr}");
    let replay_file = Temp::with("fuzz-unused-arr-replay.rc", &replay_src);
    let t = recant(&["test", replay_file.path().to_str().expect("path")]);
    assert_eq!(t.code, Exit::Ok, "{t:?}");
}

#[test]
fn arithmetic_runs_and_fuzzes_with_branch_tokens_on_both_engines() {
    let file = Temp::with(
        "arithmetic-fuzz.rc",
        "\
u32 a
u32 b
u32 y
u32 out
procedure step(u32 n, u32 d, u32 k, u32 result)
  result ^= (n / d + n % d) << k
procedure main
  requires b != 0
  ensures a == old(a)
  with if a != 0 then a -= 1 fi do call step(a, b, y, out) end;
  call step(a, b, y, out);
  uncall step(a, b, y, out)
// run: [7, 3, 2, 0, 0] -> [7, 3, 2, 8, 0]
",
    );
    let path = file.path().to_str().unwrap();
    let tested = recant(&["test", path, "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    let randomized = fuzz(path, &["--json"]);
    assert_eq!(randomized.code, Exit::Ok, "{randomized:?}");
    assert_eq!(count(&randomized.out, "checked"), 64);
    let linted = recant(&["lint", path]);
    assert_eq!(linted.code, Exit::Ok, "{linted:?}");
    let documented = recant(&["doc", path]);
    assert_eq!(documented.code, Exit::Ok, "{documented:?}");
    let cost = recant(&["cost", path, "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    assert_eq!(count(&cost.out, "branch_token_words"), 1);
    assert_eq!(count(&cost.out, "erased_bits"), 0);
}

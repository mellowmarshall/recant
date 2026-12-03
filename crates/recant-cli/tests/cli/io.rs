use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

#[test]
fn run_io_matches_mir_and_emu_and_checks_each_stop() {
    let file = Temp::with(
        "io.rc",
        "struct Word { u32 x }\nstruct Word s\nprocedure main\n in_exch s.x;\n s.x += 3;\n out_commit s.x\n",
    );
    let file = file.path().to_str().unwrap();
    for engine in ["mir", "emu"] {
        let result = recant(&["run", file, "--engine", engine, "--input", "0xffffffff,15"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out, "[2] out [2]\n");
        for (args, stop, trap) in [
            (vec![], "SIn", "TIn"),
            (vec!["--store", "10", "--input", "4"], "SNull", "TNull"),
            (vec!["--store", "2", "--backward"], "SHorizon", "THorizon"),
        ] {
            let mut cmd = vec!["run", file, "--engine", engine];
            cmd.extend(args);
            let result = recant(&cmd);
            assert_eq!(result.code, Exit::Stop, "{result:?}");
            assert_eq!(result.out, format!("stop {stop}\n"));
            if engine == "emu" {
                assert!(result.err.contains(trap), "{result:?}");
            }
        }
    }
}

#[test]
fn test_io_vectors_on_both_engines_and_report_mismatches() {
    let source = include_str!("../../../../spec/lang/io/stream.rc");
    let good = Temp::with("vectors.rc", source);
    let result = recant(&["test", good.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let bad = Temp::with("wrong-output.rc", &source.replace("out [9]", "out [8]"));
    let result = recant(&["test", bad.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(
        result.out.contains("mir output: want [8], got [9]"),
        "{result:?}"
    );
    assert!(
        result.out.contains("emu output: want [8], got [9]"),
        "{result:?}"
    );
}

#[test]
fn profile_and_analyze_io_show_each_engines_output() {
    let file = Temp::with(
        "profile-io.rc",
        "x\nprocedure main\n in_exch x;\n x += 2;\n out_commit x\n",
    );
    for command in ["profile", "analyze"] {
        let path = file.path().to_str().unwrap();
        let result = recant(&[command, path, "--input", "12", "--json"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(
            result.out.matches("\"output\":[14]").count(),
            2,
            "{result:?}"
        );
    }
}

#[test]
fn io_horizons_skip_optimization_and_refuse_smt_proofs() {
    let source = "x\nprocedure main\n x ^= 7;\n x ^= 7;\n in_exch x;\n out_commit x\n";
    let program = recant_syntax::parse(source).unwrap();
    let module = recant_mir::lower::lower(&program).unwrap();
    let (optimized, _) = recant_opt::pipeline::optimize(&module);
    assert_eq!(optimized, module);

    let checked = recant_mir::wf::check(&module).unwrap();
    let compiled = recant_backend::compile(&checked).unwrap();
    let Err(error) = recant_smt::sim_backend::backend(&checked, &compiled, "io") else {
        panic!("the certificate omitted the input and output streams");
    };
    assert!(
        error.to_string().contains("does not model I/O horizons"),
        "{error}"
    );
}

#[test]
fn lint_does_not_suggest_parkz_after_in_exch() {
    let mut source = String::from("a\nprocedure main\n local t = 0 do\n  in_exch t;\n");
    for _ in 0..80 {
        source.push_str("  a += 1;\n");
    }
    source.push_str("  out_commit t;\n  burn t\n delocal t = 0\n");
    let file = Temp::with("lint-io.rc", &source);
    let result = recant(&["lint", file.path().to_str().unwrap()]);
    assert!(
        !result.out.contains("parkz") && !result.out.contains("wakez"),
        "{result:?}"
    );
}

#[test]
fn fuzz_handles_out_commit_and_agrees_on_in_exch_stops() {
    let out_file = Temp::with(
        "fuzz-out.rc",
        "x\nprocedure main\n x += 2;\n out_commit x\n",
    );
    let out_path = out_file.path().to_str().unwrap();
    for engine in ["mir", "emu", "both"] {
        let result = recant(&["fuzz", out_path, "--engine", engine, "--iterations", "5"]);
        assert_eq!(result.code, Exit::Ok, "{engine}: {result:?}");
        assert!(result.out.starts_with("PASS "), "{engine}: {result:?}");
    }

    let in_file = Temp::with(
        "fuzz-in.rc",
        "x y\nprocedure main\n in_exch x;\n x += 2;\n out_commit x\n",
    );
    let in_path = in_file.path().to_str().unwrap();
    let result = recant(&["fuzz", in_path, "--engine", "both", "--iterations", "5"]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(!result.out.contains("engine_mismatch"), "{result:?}");
    assert!(result.out.contains("\nstop: "), "{result:?}");
}

#[test]
fn bindgen_refuses_io_horizons() {
    let file = Temp::with("bindgen-io.rc", "x\nprocedure main\n out_commit x\n");
    let path = file.path().to_str().unwrap();
    for lang in ["c", "rust"] {
        let result = recant(&["bindgen", path, "--lang", lang]);
        assert_eq!(result.code, Exit::Compile, "{lang}: {result:?}");
        assert!(result.err.contains("I/O horizon"), "{lang}: {result:?}");
    }
}

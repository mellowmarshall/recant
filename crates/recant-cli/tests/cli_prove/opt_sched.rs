//! CLI integration tests for `--opt-sched` (#2227, Part of #2001):
//! opt-in Pass 3 reversible R-MIR DAG scheduler across `mir`, `build` (`asm`
//! and `--emit c`), `run`, and `profile` (`--core` and `--energy`).

use crate::support::root;
use crate::support::{csv, examples_dir, no_tools, recant, recant_tools};
use recant_ast::runs::runs;
use recant_cli::exit::Exit;
use recant_cli::opt_pebble::NEEDS_OPT;
use recant_cli::opt_sched::{NOT_LIFTED, SKIP_ASSERT};
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Trap};
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::ir::Module;
use recant_mir::{lower::lower, wf};
use recant_opt::sched::schedule;
use std::path::PathBuf;

fn p(path: &std::path::Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}

fn scoped(name: &str) -> String {
    p(&examples_dir().join("scoped").join(name))
}

fn example(name: &str) -> String {
    p(&examples_dir().join(name))
}

fn app(name: &str) -> String {
    p(&root().join("spec/apps").join(name))
}

fn dot_fixture() -> String {
    p(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pebble_dot_product.rc"))
}

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses and checks");
    lower(&parsed).expect("lowers")
}

fn format_store(start: &[u32], nvars: usize) -> String {
    let (vars, mem) = start.split_at(nvars);
    if mem.is_empty() {
        csv(vars)
    } else {
        format!("{} m {}", csv(vars), csv(mem))
    }
}

#[test]
fn opt_sched_reorders_stdlib_kernels_and_preserves_round_trip_parity() {
    for name in ["fir_array.rc", "crc32_byte.rc", "pid_struct.rc"] {
        let path = scoped(name);
        let src = std::fs::read_to_string(&path).expect("example source");
        let nvars = lower_src(&src).vars.len();
        let run = runs(&src).expect("run lines").swap_remove(0);
        let store = format_store(&run.start, nvars);
        let fuel = run.fuel.to_string();
        let budget = run.budget.to_string();

        let mir_plain = recant(&["mir", &path]);
        let mir_sched = recant(&["mir", &path, "--opt-sched"]);
        assert_eq!(
            (mir_plain.code, mir_plain.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert_eq!(
            (mir_sched.code, mir_sched.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert_ne!(
            mir_sched.out, mir_plain.out,
            "{name}: expected reordered R-MIR"
        );

        let build_plain = recant(&["build", &path, "--json"]);
        let build_sched = recant(&["build", &path, "--opt-sched", "--json"]);
        assert_eq!(
            (build_plain.code, build_plain.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert_eq!(
            (build_sched.code, build_sched.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert!(
            !build_plain.out.contains("opt_sched"),
            "{name}: {}",
            build_plain.out
        );
        assert!(
            build_sched.out.contains("\"opt\":false,"),
            "{name}: {}",
            build_sched.out
        );
        assert!(
            build_sched.out.contains("\"opt_sched\":true,"),
            "{name}: {}",
            build_sched.out
        );
        assert_ne!(
            build_sched.out, build_plain.out,
            "{name}: expected reordered asm"
        );

        let rt_plain = recant(&[
            "run",
            &path,
            "--store",
            &store,
            "--fuel",
            &fuel,
            "--budget",
            &budget,
            "--round-trip",
            "--engine",
            "both",
            "--json",
        ]);
        let rt_sched = recant(&[
            "run",
            &path,
            "--store",
            &store,
            "--fuel",
            &fuel,
            "--budget",
            &budget,
            "--round-trip",
            "--engine",
            "both",
            "--json",
            "--opt-sched",
        ]);
        assert_eq!(
            (rt_plain.code, rt_plain.err.as_str()),
            (Exit::Ok, ""),
            "{name}: {rt_plain:?}"
        );
        assert_eq!(
            (rt_sched.code, rt_sched.err.as_str()),
            (Exit::Ok, ""),
            "{name}: {rt_sched:?}"
        );
        assert!(
            !rt_plain.out.contains("opt_sched"),
            "{name}: {}",
            rt_plain.out
        );
        assert!(
            rt_sched.out.contains("\"opt\":false,\"opt_sched\":true,"),
            "{name}: {}",
            rt_sched.out
        );
        assert!(
            rt_sched.out.contains("\"match\":true,\"passed\":true,"),
            "{name}: {}",
            rt_sched.out
        );

        let end_plain = recant(&["run", &path, "--store", &store, "--engine", "emu"]);
        let end_sched = recant(&[
            "run",
            &path,
            "--store",
            &store,
            "--engine",
            "emu",
            "--opt-sched",
        ]);
        assert_eq!(
            (end_plain.code, end_sched.code),
            (Exit::Ok, Exit::Ok),
            "{name}"
        );
        assert_eq!(
            end_sched.out, end_plain.out,
            "{name}: scheduled final store must match"
        );
        assert_eq!(end_sched.err, "", "{name}: unexpected stderr");

        let trace = recant(&[
            "run",
            &path,
            "--store",
            &store,
            "--fuel",
            &fuel,
            "--budget",
            &budget,
            "--trace",
            "--trace-limit",
            "5",
            "--json",
            "--opt-sched",
        ]);
        assert_eq!(
            (trace.code, trace.err.as_str()),
            (Exit::Ok, ""),
            "{name}: {trace:?}"
        );
        assert!(
            trace.out.ends_with(",\"opt_sched\":true}\n"),
            "{name}: {}",
            trace.out
        );
        assert!(
            trace.out.contains("\"line\":null"),
            "{name}: stale SourceMap must be dropped: {}",
            trace.out
        );

        let prof_plain = recant(&[
            "profile", &path, "--store", &store, "--fuel", &fuel, "--budget", &budget, "--core",
        ]);
        let prof_sched = recant(&[
            "profile",
            &path,
            "--store",
            &store,
            "--fuel",
            &fuel,
            "--budget",
            &budget,
            "--core",
            "--opt-sched",
        ]);
        assert_eq!(
            (prof_plain.code, prof_sched.code),
            (Exit::Ok, Exit::Ok),
            "{name}"
        );
        assert_eq!(prof_sched.err, "", "{name}: unexpected stderr");
        assert!(prof_sched.out.contains("PISA-T outcome:"), "{name}");
    }
}

#[test]
fn opt_sched_built_assembly_improves_dual_issue_bundles_and_cycles_on_core_model() {
    let t = Timing::at(10e6).expect("10 MHz timing");
    for name in ["fir_array.rc", "crc32_byte.rc", "pid_struct.rc"] {
        let path = scoped(name);
        let src = std::fs::read_to_string(&path).expect("example source");
        let orig = lower_src(&src);
        let run = runs(&src).expect("run lines").swap_remove(0);
        let msize = (run.start.len() - orig.vars.len()) as u32;

        let plain_asm = recant(&["build", &path]);
        let sched_asm = recant(&["build", &path, "--opt-sched"]);
        assert_eq!(
            (plain_asm.code, plain_asm.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert_eq!(
            (sched_asm.code, sched_asm.err.as_str()),
            (Exit::Ok, ""),
            "{name}"
        );
        assert_ne!(sched_asm.out, plain_asm.out, "{name}: assembly must change");

        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name}: expected scheduled blocks");
        let comp_plain = recant_backend::compile_mem(&wf::check(&orig).expect("wf"), msize)
            .expect("plain compile");
        let comp_sched = recant_backend::compile_mem(&wf::check(&sched_mod).expect("wf"), msize)
            .expect("sched compile");

        let img_plain = assemble(&plain_asm.out).expect("plain asm assembles");
        let img_sched = assemble(&sched_asm.out).expect("sched asm assembles");
        assert_eq!(
            img_plain.machine.prog, comp_plain.program.machine.prog,
            "{name}: plain CLI build parity"
        );
        assert_eq!(
            img_sched.machine.prog, comp_sched.program.machine.prog,
            "{name}: sched CLI build parity"
        );
        assert_ne!(
            img_sched.machine.prog, img_plain.machine.prog,
            "{name}: assembled words must differ"
        );

        let m_plain = comp_plain.load(&run.start, Dir::Forward);
        let m_sched = comp_sched.load(&run.start, Dir::Forward);
        let lock_plain = there_and_back_on(
            Core::new(t, UnFetch::Carried, vec![m_plain.clone()]).with_dual_issue(),
            DEFAULT_STEPS,
        )
        .unwrap_or_else(|e| panic!("{name} plain lockstep: {e}"));
        let lock_sched = there_and_back_on(
            Core::new(t, UnFetch::Carried, vec![m_sched.clone()]).with_dual_issue(),
            DEFAULT_STEPS,
        )
        .unwrap_or_else(|e| panic!("{name} sched lockstep: {e}"));
        assert_eq!(
            lock_sched.legs[0][0].retired, lock_plain.legs[0][0].retired,
            "{name}: retired parity"
        );

        let mut c_plain = Core::new(t, UnFetch::Carried, vec![m_plain]).with_dual_issue();
        let mut c_sched = Core::new(t, UnFetch::Carried, vec![m_sched]).with_dual_issue();
        c_plain
            .run(DEFAULT_STEPS, |_, _| {})
            .expect("plain core run");
        c_sched
            .run(DEFAULT_STEPS, |_, _| {})
            .expect("sched core run");
        assert_eq!(c_plain.outcome(0).trap(), Some(Trap::THalt), "{name}");
        assert_eq!(c_sched.outcome(0).trap(), Some(Trap::THalt), "{name}");
        assert_eq!(
            c_sched.threads[0].m.regs, c_plain.threads[0].m.regs,
            "{name}: regs parity"
        );
        assert_eq!(
            c_sched.threads[0].m.mem, c_plain.threads[0].m.mem,
            "{name}: mem parity"
        );
        assert!(
            c_sched.events.bundles > c_plain.events.bundles,
            "{name}: expected more dual-issue bundles ({} -> {})",
            c_plain.events.bundles,
            c_sched.events.bundles
        );
        assert!(
            c_sched.events.cycles < c_plain.events.cycles,
            "{name}: expected fewer dual-issue cycles ({} -> {})",
            c_plain.events.cycles,
            c_sched.events.cycles
        );
    }
}

#[test]
fn opt_sched_runs_on_io_app_without_opt_and_warns_on_can_assert() {
    let auth = app("authenticator.rc");
    let build_plain = recant(&["build", &auth]);
    let build_sched = recant(&["build", &auth, "--opt-sched"]);
    assert_eq!((build_plain.code, build_plain.err.as_str()), (Exit::Ok, ""));
    assert_eq!((build_sched.code, build_sched.err.as_str()), (Exit::Ok, ""));
    assert_ne!(
        build_sched.out, build_plain.out,
        "authenticator should reorder barrier-free blocks"
    );

    let mir_plain = recant(&["mir", &auth]);
    let mir_sched = recant(&["mir", &auth, "--opt-sched"]);
    assert_eq!((mir_plain.code, mir_sched.code), (Exit::Ok, Exit::Ok));
    assert_eq!(
        mir_sched.err, "",
        "authenticator --opt-sched must not emit --opt I/O warning"
    );
    assert_ne!(mir_sched.out, mir_plain.out);

    let c_sched = recant(&["build", &auth, "--emit", "c", "--opt-sched"]);
    assert_eq!((c_sched.code, c_sched.err.as_str()), (Exit::Ok, ""));
    assert!(!c_sched.out.is_empty());

    let input = "1,2,3,4,5,6,7,8";
    let run_plain = recant(&[
        "run", &auth, "--input", input, "--engine", "emu", "--steps", "2000000",
    ]);
    let run_sched = recant(&[
        "run",
        &auth,
        "--input",
        input,
        "--engine",
        "emu",
        "--steps",
        "2000000",
        "--opt-sched",
    ]);
    assert_eq!((run_plain.code, run_sched.code), (Exit::Ok, Exit::Ok));
    assert_eq!(run_sched.err, "");
    assert_eq!(
        run_sched.out, run_plain.out,
        "authenticator scheduled output must match"
    );

    let auv = app("auv_nav_tick.rc");
    let auv_plain = recant(&["mir", &auv]);
    let auv_sched = recant(&["mir", &auv, "--opt-sched"]);
    assert_eq!((auv_plain.code, auv_sched.code), (Exit::Ok, Exit::Ok));
    assert_eq!(
        auv_sched.out, auv_plain.out,
        "can_assert module must be unchanged"
    );
    assert_eq!(auv_sched.err.trim(), SKIP_ASSERT, "{}", auv_sched.err);

    let unchanged = scoped("popcount.rc");
    let pop_plain = recant(&["build", &unchanged]);
    let pop_sched = recant(&["build", &unchanged, "--opt-sched"]);
    assert_eq!((pop_plain.code, pop_sched.code), (Exit::Ok, Exit::Ok));
    assert_eq!(pop_sched.out, pop_plain.out);
    assert_eq!(pop_sched.err, "", "clean no-op schedule must stay silent");
}

#[test]
fn opt_sched_composition_cgen_and_guardrails() {
    let fir = scoped("fir_array.rc");
    let fir_src = std::fs::read_to_string(&fir).expect("fir_array");
    let nvars = lower_src(&fir_src).vars.len();
    let run = runs(&fir_src).expect("run lines").swap_remove(0);
    let store = format_store(&run.start, nvars);
    let budget = run.budget.to_string();

    let combined = recant_tools(
        &[
            "run",
            &fir,
            "--store",
            &store,
            "--budget",
            &budget,
            "--round-trip",
            "--engine",
            "both",
            "--json",
            "--opt",
            "--opt-sched",
        ],
        &no_tools(),
    );
    assert_eq!(combined.code, Exit::Ok, "{combined:?}");
    assert!(
        combined.out.contains("\"opt\":true,\"opt_sched\":true,"),
        "{}",
        combined.out
    );
    assert!(
        combined.out.contains("\"match\":true,\"passed\":true,"),
        "{}",
        combined.out
    );

    let expr = example("expressions.rc");
    let expr_src = std::fs::read_to_string(&expr).expect("expressions");
    let erun = runs(&expr_src).expect("run lines").swap_remove(0);
    let estore = csv(&erun.start);
    let expr_plain = recant(&["run", &expr, "--store", &estore]);
    let expr_both = recant_tools(
        &[
            "run",
            &expr,
            "--store",
            &estore,
            "--round-trip",
            "--engine",
            "both",
            "--opt",
            "--opt-sched",
        ],
        &no_tools(),
    );
    assert_eq!(
        (expr_plain.code, expr_both.code),
        (Exit::Ok, Exit::Ok),
        "{expr_both:?}"
    );
    assert!(
        expr_both.out.contains("engines: match\n"),
        "{}",
        expr_both.out
    );

    let dot = dot_fixture();
    let triple = recant_tools(
        &[
            "build",
            &dot,
            "--opt",
            "--opt-pebble",
            "--opt-sched",
            "--json",
        ],
        &no_tools(),
    );
    assert_eq!(triple.code, Exit::Ok, "{triple:?}");
    assert!(
        triple.out.contains("\"opt\":true,")
            && triple
                .out
                .contains("\"opt_pebble\":true,\"opt_sched\":true,"),
        "{}",
        triple.out
    );

    let c_plain = recant(&["build", &fir, "--emit", "c"]);
    let c_sched = recant(&["build", &fir, "--emit", "c", "--opt-sched"]);
    assert_eq!((c_plain.code, c_sched.code), (Exit::Ok, Exit::Ok));
    assert_eq!(c_sched.err, "");
    assert_ne!(
        c_sched.out, c_plain.out,
        "C99 output should reflect scheduled R-MIR"
    );

    for cmd in ["mir", "build", "run", "profile"] {
        let bad = recant(&[cmd, &fir, "--opt-pebble", "--opt-sched"]);
        assert_eq!(bad.code, Exit::Usage, "{cmd}: {bad:?}");
        assert!(bad.err.contains(NEEDS_OPT), "{cmd}: {}", bad.err);
    }
    for extra in [&["--opt-sched"][..], &["--opt", "--opt-sched"][..]] {
        let args = [&["profile", "k.ll", "--lift", "f"][..], extra].concat();
        let bad = recant(&args);
        assert_eq!(bad.code, Exit::Usage, "{args:?}: {bad:?}");
        assert!(bad.err.contains(NOT_LIFTED), "{args:?}: {}", bad.err);
    }

    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok);
    assert!(help.out.contains("--opt-sched"), "{}", help.out);
    let bash = recant(&["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok);
    assert!(bash.out.contains("--opt-sched"), "{}", bash.out);
}

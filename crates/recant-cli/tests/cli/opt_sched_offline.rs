use crate::support::{csv, examples_dir, no_tools, recant_tools};
use recant_ast::runs::runs;
use recant_cli::exit::Exit;
use recant_cli::opt_sched::NO_SCHED;
use recant_mir::ir::Module;
use recant_mir::lower::lower;

fn scoped(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .display()
        .to_string()
}

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses");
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
fn opt_sched_fails_closed_offline_without_z3_and_stays_silent_on_noop() {
    let fir = scoped("fir_array.rc");
    let crc = scoped("crc32_byte.rc");
    let pid = scoped("pid_struct.rc");

    for file in [&fir, &crc, &pid] {
        let with = recant_tools(&["build", file, "--opt-sched"], &no_tools());
        let plain = recant_tools(&["build", file], &no_tools());
        assert_eq!((with.code, &with.out), (Exit::Ok, &plain.out), "{file}");
        assert_eq!(
            with.err.matches(NO_SCHED).count(),
            1,
            "{file}: {}",
            with.err
        );
        assert!(
            with.err
                .contains("scheduling needs its certificate, and there is no Z3"),
            "{file}: {}",
            with.err
        );
    }

    let mir_with = recant_tools(&["mir", &fir, "--opt-sched"], &no_tools());
    let mir_plain = recant_tools(&["mir", &fir], &no_tools());
    assert_eq!((mir_with.code, &mir_with.out), (Exit::Ok, &mir_plain.out));
    assert!(mir_with.err.contains(NO_SCHED), "{}", mir_with.err);

    let c_with = recant_tools(&["build", &fir, "--emit", "c", "--opt-sched"], &no_tools());
    let c_plain = recant_tools(&["build", &fir, "--emit", "c"], &no_tools());
    assert_eq!((c_with.code, &c_with.out), (Exit::Ok, &c_plain.out));
    assert!(c_with.err.contains(NO_SCHED), "{}", c_with.err);

    let fir_src = std::fs::read_to_string(&fir).expect("fir_array");
    let nvars = lower_src(&fir_src).vars.len();
    let run = runs(&fir_src).expect("run lines").swap_remove(0);
    let store = format_store(&run.start, nvars);
    let run_with = recant_tools(
        &[
            "run",
            &fir,
            "--store",
            &store,
            "--engine",
            "emu",
            "--opt-sched",
        ],
        &no_tools(),
    );
    let run_plain = recant_tools(
        &["run", &fir, "--store", &store, "--engine", "emu"],
        &no_tools(),
    );
    assert_eq!((run_with.code, &run_with.out), (Exit::Ok, &run_plain.out));
    assert!(run_with.err.contains(NO_SCHED), "{}", run_with.err);

    let noop = scoped("popcount.rc");
    let pop_with = recant_tools(&["build", &noop, "--opt-sched"], &no_tools());
    let pop_plain = recant_tools(&["build", &noop], &no_tools());
    assert_eq!(
        (pop_with.code, &pop_with.out, pop_with.err.as_str()),
        (Exit::Ok, &pop_plain.out, "")
    );
}

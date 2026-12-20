//! `--opt` on a module the passes give back as it is (#2208): one warning
//! on stderr names the reason, and the outputs are those of the run
//! without `--opt`. A module the passes do optimize gets no such warning.

use crate::support::{Temp, examples_dir, no_tools, recant, recant_tools};
use recant_cli::certify::{NO_Z3, SKIP_ASSERT, SKIP_IO};
use recant_cli::exit::Exit;
use recant_mir::ir::Module;
use recant_mir::{lower::lower, print::print};
use recant_opt::pipeline::{Skip, optimize};
use recant_smt::solver::Z3;

const IO: &str = "x y\nprocedure main\n  in_exch x;\n  x += 2;\n  out_commit x;\n  in_exch y\n";

const DIV: &str = "x y\nprocedure main\n  y += x / 3;\n  x += 1\n";

fn lowered(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("checks")
}

/// Without Z3, `err` is the solver warning and then `want` (if any); with
/// it, `want` alone.
fn warned(err: &str, solver: bool, want: Option<&str>) -> bool {
    let mut lines = err.lines();
    (solver || lines.next().is_some_and(|l| l.starts_with(NO_Z3)))
        && lines.next() == want
        && lines.next().is_none()
}

/// `run` with and without `--opt`: the same stdout, and with `--opt` the
/// stderr of [`warned`], with and without the solver.
fn same_run(file: &Temp, args: &[&str], want: Option<&str>) {
    let p = file.path().to_str().expect("UTF-8 path");
    let base = [&["run", p][..], args].concat();
    let plain = recant_tools(&base, &no_tools());
    assert_eq!(
        (plain.code, plain.err.as_str()),
        (Exit::Ok, ""),
        "{plain:?}"
    );
    let opt = recant_tools(&[&base[..], &["--opt"]].concat(), &no_tools());
    assert_eq!(opt.code, Exit::Ok, "{opt:?}");
    assert_eq!(opt.out, plain.out, "{opt:?}");
    assert!(warned(&opt.err, false, want), "{opt:?}");
    if Z3::from_env().is_ok() {
        let z3 = recant(&[&base[..], &["--opt"]].concat());
        assert_eq!((z3.code, &z3.out), (Exit::Ok, &plain.out), "{z3:?}");
        assert!(warned(&z3.err, true, want), "{z3:?}");
    }
}

#[test]
fn opt_warns_once_and_keeps_a_module_with_io() {
    let m = lowered(IO);
    assert_eq!(optimize(&m).0, m);
    assert_eq!(optimize(&m).1.skipped, Some(Skip::Io));
    let file = Temp::with("opt-skip-io.rc", IO);
    same_run(&file, &["--store", "0,0", "--input", "7,13"], Some(SKIP_IO));
}

#[test]
fn opt_warns_once_and_keeps_a_module_with_a_division() {
    let m = lowered(DIV);
    assert_eq!(optimize(&m).0, m);
    assert_eq!(optimize(&m).1.skipped, Some(Skip::CanAssert));
    let file = Temp::with("opt-skip-div.rc", DIV);
    same_run(&file, &["--store", "7,0"], Some(SKIP_ASSERT));
    let p = file.path().to_str().expect("UTF-8 path");
    for cmd in [
        &["mir", p][..],
        &["build", p],
        &["profile", p],
        &["cost", p],
    ] {
        let r = recant_tools(&[cmd, &["--opt"]].concat(), &no_tools());
        assert_eq!(r.code, Exit::Ok, "{cmd:?}: {r:?}");
        assert!(warned(&r.err, false, Some(SKIP_ASSERT)), "{cmd:?}: {r:?}");
        let plain = recant_tools(cmd, &no_tools());
        assert_eq!((plain.code, plain.err.as_str()), (Exit::Ok, ""), "{cmd:?}");
    }
}

#[test]
fn opt_that_rewrites_adds_no_warning() {
    let path = examples_dir().join("linear_layer.rc");
    let m = lowered(&std::fs::read_to_string(&path).expect("the example"));
    let (kept, report) = optimize(&m);
    assert_eq!(report.skipped, None);
    assert_ne!(kept, m, "the region is rewritten");
    let p = path.to_str().expect("UTF-8 path");
    let r = recant_tools(&["mir", p, "--opt"], &no_tools());
    assert_eq!((r.code, r.out.as_str()), (Exit::Ok, print(&kept).as_str()));
    assert!(warned(&r.err, false, None), "{r:?}");
}

#[test]
fn opt_optimizes_pure_blocks_alongside_io_and_division_without_skip_warning() {
    let mixed_io = "x y\nprocedure main\n  in_exch x;\n  x ^= 0;\n  if y == 0 then\n    x ^= 0\n  else\n    skip\n  fi;\n  out_commit x\n";
    let m_io = lowered(mixed_io);
    let (kept_io, rep_io) = optimize(&m_io);
    assert_eq!(rep_io.skipped, None);
    assert_eq!(kept_io.main.blocks[0], m_io.main.blocks[0]);
    assert_ne!(kept_io.main.blocks, m_io.main.blocks);
    let f_io = Temp::with("opt-mixed-io.rc", mixed_io);
    same_run(&f_io, &["--store", "0,0", "--input", "7"], None);

    let mixed_div = "x y\nprocedure main\n  y += x / 3;\n  x ^= 0;\n  if y == 0 then\n    x ^= 0\n  else\n    skip\n  fi\n";
    let m_div = lowered(mixed_div);
    let (kept_div, rep_div) = optimize(&m_div);
    assert_eq!(rep_div.skipped, None);
    assert_eq!(kept_div.main.blocks[0], m_div.main.blocks[0]);
    assert_ne!(kept_div.main.blocks, m_div.main.blocks);
    let f_div = Temp::with("opt-mixed-div.rc", mixed_div);
    same_run(&f_div, &["--store", "7,0"], None);
}

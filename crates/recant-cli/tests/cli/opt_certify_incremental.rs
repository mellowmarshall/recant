#![doc = "CLI incremental `--opt` certification parity, refusal, and `.pisa` output tests (#1926)."]

use crate::opt::literal_off_by_one;
use crate::opt_park::{
    MOVED, lowered as park_lowered, real as parked_real, wrong_in_the_parked_span,
};
use crate::support::{Temp, examples_dir, no_tools, recant, recant_tools};
use recant_backend::compile_mem;
use recant_cli::certify::{Session as CliSession, optimized, proves};
use recant_cli::exit::Exit;
use recant_mir::ir::{BinOp, Expr, Instr, Module};
use recant_mir::{lower, wf};
use recant_opt::pipeline::{optimize, optimize_checked};
use recant_smt::cert_cache::Cache;
use recant_smt::rewrite_cert::{Session as SmtSession, rewrite};
use recant_smt::solver::{ATTEMPT_RLIMIT, Z3};
use std::path::PathBuf;
use std::sync::Arc;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_module(rel: &str) -> Module {
    let path = repo_root().join(rel);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let prog =
        recant_syntax::parse_file_checked(&path, &src).unwrap_or_else(|d| panic!("{rel}: {d:?}"));
    lower::lower(&prog).unwrap_or_else(|e| panic!("{rel}: {e:?}"))
}

fn pisa_text(m: &Module, msize: u32) -> String {
    let checked = wf::check(m).expect("well formed");
    let compiled = compile_mem(&checked, msize).expect("compiles");
    compiled.asm
}

#[test]
fn opt_park_and_showcase_fixtures_match_full_certs_keys_and_pisa() {
    let cache = Cache::at(std::path::Path::new("cli-parity-cache"), "pin");
    for p in parked_real() {
        let mut session = SmtSession::new();
        let (inc_opt, _) = optimize_checked(&p.module, &mut |before, after| {
            let step = session
                .prepare(before, after, "--opt")
                .unwrap_or_else(|e| panic!("{}: {e:?}", p.name));
            let full = rewrite(
                &wf::check(before).expect("before wf"),
                &wf::check(after).expect("after wf"),
                "--opt",
            )
            .expect("full rewrite");
            assert_eq!(step.certs().len(), full.len(), "{}", p.name);
            for (a, b) in step.certs().iter().zip(&full) {
                assert_eq!((&a.name, &a.query), (&b.name, &b.query), "{}", p.name);
                assert_eq!(
                    cache.key(&a.query, ATTEMPT_RLIMIT),
                    cache.key(&b.query, ATTEMPT_RLIMIT),
                    "{}",
                    p.name
                );
            }
            session.commit(step);
            true
        });
        let (base_opt, _) = optimize(&p.module);
        assert_eq!(inc_opt, base_opt, "{}", p.name);
        assert_eq!(
            pisa_text(&inc_opt, p.msize),
            pisa_text(&base_opt, p.msize),
            "{}: .pisa parity",
            p.name
        );
    }

    let showcases = [
        "spec/lang/ed2027/checksum_showcase.rc",
        "spec/lang/ed2027/matrix_showcase.rc",
        "spec/lang/ed2027/galois_showcase.rc",
        "spec/lang/ed2027/sponge_showcase.rc",
        "spec/lang/ed2027/sort_showcase.rc",
        "spec/lang/ed2027/cipher_showcase.rc",
        "spec/lang/ed2027/number_showcase.rc",
        "spec/lang/ed2027/filter_showcase.rc",
        "spec/lang/ed2027/bignum_showcase.rc",
    ];
    recant_smt::cert_par::each(&showcases, |&rel| {
        let m = load_module(rel);
        let mut session = SmtSession::new();
        let (inc_opt, _) = optimize_checked(&m, &mut |before, after| {
            let step = session
                .prepare(before, after, "--opt")
                .unwrap_or_else(|e| panic!("{rel}: {e:?}"));
            session.commit(step);
            true
        });
        let (base_opt, _) = optimize(&m);
        assert_eq!(inc_opt, base_opt, "{rel}");
        assert_eq!(
            pisa_text(&inc_opt, 1024),
            pisa_text(&base_opt, 1024),
            "{rel}: .pisa parity"
        );
    });
}

#[test]
fn cli_session_proves_refuses_and_builds_identically_with_z3_when_present() {
    let Ok(z3) = Z3::from_env() else {
        return;
    };
    for rel in [
        "spec/lang/examples/linear_layer.rc",
        "spec/lang/examples/expressions.rc",
    ] {
        let m = load_module(rel);
        let mut session = CliSession::new();
        let mut rejected_then_proved = 0usize;
        let (kept, _) = optimize_checked(&m, &mut |before, after| {
            let mut wrong = after.clone();
            assert!(literal_off_by_one(&mut wrong), "{rel}: has literal");
            let inc_err = session
                .proves(&z3, before, &wrong)
                .expect_err("wrong constant refuted incrementally");
            let full_err = proves(&z3, before, &wrong).expect_err("wrong constant refuted");
            assert!(inc_err.contains("Refuted"), "{rel}: {inc_err}");
            assert_eq!(inc_err, full_err, "{rel}");
            rejected_then_proved += 1;
            session
                .proves(&z3, before, after)
                .unwrap_or_else(|e| panic!("{rel}: valid rewrite failed after rejection: {e}"));
            true
        });
        assert_eq!(kept, optimize(&m).0, "{rel}");
        assert_eq!(optimized(&m), kept, "{rel}");
        assert!(rejected_then_proved > 0, "{rel}");
    }

    let (pid_parked, pid_bad) = wrong_in_the_parked_span();
    let mut pid_session = CliSession::new();
    let pid_bad_inc = pid_session
        .proves(&z3, &pid_parked.module, &pid_bad)
        .expect_err("wrong constant in parked span refuted incrementally");
    assert!(pid_bad_inc.contains("Refuted"), "{pid_bad_inc}");
    assert_eq!(
        pid_bad_inc,
        proves(&z3, &pid_parked.module, &pid_bad).expect_err("full parked refutation")
    );
    let pid_opt = optimized(&pid_parked.module);
    assert_eq!(pid_opt, optimize(&pid_parked.module).0);
    pid_session
        .proves(&z3, &pid_parked.module, &pid_opt)
        .expect("valid pid_struct proves on same session after rejection");

    let fir = load_module("spec/lang/examples/scoped/fir.rc");
    let mut bad_mem = fir.clone();
    let addr = bad_mem
        .main
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .find_map(|i| match i {
            Instr::Mem { addr, .. } => Some(addr),
            _ => None,
        })
        .expect("fir memory op");
    *addr = Expr::Bin(BinOp::Xor, Box::new(addr.clone()), Box::new(Expr::Lit(1)));
    let mut fir_session = CliSession::new();
    let inc_mem_err = fir_session
        .proves(&z3, &fir, &bad_mem)
        .expect_err("corrupt memory address refuted");
    assert!(inc_mem_err.contains("Refuted"), "{inc_mem_err}");
    assert_eq!(
        inc_mem_err,
        proves(&z3, &fir, &bad_mem).expect_err("full mem refutation")
    );

    let (park_ok, park_bad) = (park_lowered(MOVED[0].0), park_lowered(MOVED[0].1));
    let mut park_session = CliSession::new();
    let inc_park_err = park_session
        .proves(&z3, &park_ok, &park_bad)
        .expect_err("park fault refused");
    assert_eq!(
        inc_park_err,
        proves(&z3, &park_ok, &park_bad).expect_err("full park refusal")
    );

    let fir_path = examples_dir().join("scoped/fir.rc");
    let fir_str = fir_path.to_str().expect("UTF-8");
    let out_cert = Temp::new("fir-cert.s");
    let out_sample = Temp::new("fir-sample.s");
    let r_cert = recant(&[
        "build",
        fir_str,
        "--msize",
        "4",
        "--opt",
        "-o",
        out_cert.path().to_str().expect("UTF-8"),
    ]);
    let r_sample = recant_tools(
        &[
            "build",
            fir_str,
            "--msize",
            "4",
            "--opt",
            "-o",
            out_sample.path().to_str().expect("UTF-8"),
        ],
        &no_tools(),
    );
    assert_eq!((r_cert.code, r_cert.err.as_str()), (Exit::Ok, ""));
    assert_eq!(r_sample.code, Exit::Ok);
    assert_eq!(
        std::fs::read(out_cert.path()).expect("cert pisa"),
        std::fs::read(out_sample.path()).expect("sample pisa"),
        "certified and sampled .pisa bytes must match on fir.rc"
    );
}

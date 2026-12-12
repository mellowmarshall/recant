use crate::support::z3;
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::lower::CoreTerms;
use recant_ast::runs::Outcome as Run;
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{BinOp as MirBinOp, Dir, Expr as MirExpr, Instr, Module};
use recant_mir::wf;
use recant_smt::cert::{Certificate, Cex, Outcome, prove_in};
use recant_smt::cert_cache::Cache;
use recant_smt::core_exec;
use recant_smt::core_terms::{self, Bin, Exp, inv};
use recant_smt::core_word;
use recant_smt::lower_cert::lower;
use recant_smt::machine::Code;
use recant_smt::model::{Response, Val, responses};
use recant_smt::rmir::Target;
use recant_smt::sim_lower::lower_sim;
use recant_smt::smtlib::{Script, Sort, eq, lit};
use recant_smt::solver;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static COLD_ID: AtomicU64 = AtomicU64::new(0);

struct ColdCache(PathBuf);

impl ColdCache {
    fn new(tag: &str) -> Self {
        let id = COLD_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "recant-smt-word-shifts-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("cold cache dir");
        Self(dir)
    }

    fn cache(&self) -> Cache {
        Cache::at(&self.0, solver::version())
    }
}

impl Drop for ColdCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn decide_cold(tag: &str, cert: &Certificate) -> Outcome {
    let dir = ColdCache::new(tag);
    prove_in(&z3(), &dir.cache(), cert, solver::LONG_RLIMIT)
        .unwrap_or_else(|e| panic!("{}: {e}", cert.name))
        .outcome
}

pub(crate) fn cex_word(cex: &Cex, id: &str) -> u32 {
    match cex.iter().find(|(k, _)| k == id) {
        Some((_, Val::Bv(w))) => u32::try_from(*w).expect("32-bit word"),
        other => panic!("missing word {id}: {other:?}"),
    }
}

#[test]
fn reader_and_wf_enforce_both_operands_for_word_shifts() {
    for (ctor, bin, smt) in [
        ("EShlw", Bin::Shl, "bvshl"),
        ("EShrw", Bin::Shr, "bvlshr"),
        ("ESarw", Bin::Sar, "bvashr"),
    ] {
        let good = CoreTerms {
            procs: String::from("PNil{}"),
            prog: format!("SUpd{{OXor{{}}, 2n, {ctor}{{EVar{{0n}}, EVar{{1n}}}}}}"),
            vars: 3,
        };
        let core = core_terms::read(&good).expect("valid word shift reads");
        let core_terms::Stmt::Upd(_, _, ref exp) = core.main else {
            panic!("expected update");
        };
        assert_eq!(
            *exp,
            Exp::Bin(bin, Box::new(Exp::Var(0)), Box::new(Exp::Var(1)))
        );
        let store = vec!["a".to_string(), "k".to_string(), "out".to_string()];
        assert_eq!(core_word::eval(exp, &store), Some(format!("({smt} a k)")));
        assert_eq!(core_word::eval(exp, &["a".to_string()]), None);

        let self_count = CoreTerms {
            procs: String::from("PNil{}"),
            prog: format!("SUpd{{OXor{{}}, 1n, {ctor}{{EVar{{0n}}, EVar{{1n}}}}}}"),
            vars: 2,
        };
        assert!(core_terms::read(&self_count).is_err());

        let oob_count = CoreTerms {
            procs: String::from("PNil{}"),
            prog: format!("SUpd{{OXor{{}}, 0n, {ctor}{{EVar{{1n}}, EVar{{5n}}}}}}"),
            vars: 2,
        };
        assert!(core_terms::read(&oob_count).is_err());

        let parked = CoreTerms {
            procs: String::from("PNil{}"),
            prog: format!(
                "SSeq{{SPark{{False{{}}, 1n}}, SUpd{{OXor{{}}, 2n, {ctor}{{EVar{{0n}}, EVar{{1n}}}}}}}}"
            ),
            vars: 3,
        };
        let parked_core = core_terms::read(&parked).expect("parked term reads");
        let mut script = Script::new();
        let vars: Vec<String> = (0..3)
            .map(|i| script.declare(&format!("x{i}"), Sort::Bv(32)))
            .collect();
        let out = core_exec::run(
            &mut script,
            &parked_core,
            (2, 0),
            &parked_core.main,
            core_exec::Out::start(vars),
        )
        .expect("parked encodes");
        assert!(script.text().contains(&Code::Parked.lit()) || out.stop == Code::Parked.lit());
    }

    let lit_shift = Exp::Shl(Box::new(Exp::Var(0)), 4);
    assert_eq!(
        core_word::eval(&lit_shift, &["x".to_string()]),
        Some(String::from("(concat ((_ extract 27 0) x) (_ bv0 4))"))
    );
}

fn mutate_first_shift_mask_count(m: &mut Module) -> bool {
    for blk in m.main.blocks.iter_mut().map(Arc::make_mut) {
        for instr in &mut blk.body {
            if let Instr::Update {
                e: MirExpr::Bin(op, _, b),
                ..
            } = instr
                && matches!(op, MirBinOp::Shl | MirBinOp::Shr | MirBinOp::Sar)
            {
                let orig = b.clone();
                **b = MirExpr::Bin(MirBinOp::And, orig, Box::new(MirExpr::Lit(31)));
                return true;
            }
        }
    }
    false
}

fn mutate_sar_to_shr(m: &mut Module) -> bool {
    for blk in m.main.blocks.iter_mut().map(Arc::make_mut) {
        for instr in &mut blk.body {
            if let Instr::Update {
                e: MirExpr::Bin(op @ MirBinOp::Sar, _, _),
                ..
            } = instr
            {
                *op = MirBinOp::Shr;
                return true;
            }
        }
    }
    false
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn word_shift_lower_certificates_prove_and_catch_incorrect_lowering() {
    let src = "a k hi lo sgn\n\
               procedure main\n\
                 hi ^= a << k;\n\
                 lo ^= a >> k;\n\
                 sgn ^= a >>$ k\n";
    let p = recant_syntax::parse(src).expect("parses");
    let terms = recant_ast::lower::lower(&p).expect("core terms");
    let module = recant_mir::lower::lower(&p).expect("R-MIR");
    let checked = wf::check(&module).expect("checked");

    let whole = lower(&terms, &checked, Target::Main, "wshift_lower").expect("lower");
    let sim = lower_sim(&terms, &checked, Target::Main, "wshift_sim").expect("lower-sim");
    assert_eq!(decide_cold("wshift_lower", &whole), Outcome::Proved);
    assert_eq!(decide_cold("wshift_sim", &sim), Outcome::Proved);

    let mut masked_rmir = module.clone();
    assert!(mutate_first_shift_mask_count(&mut masked_rmir));
    let masked_checked = wf::check(&masked_rmir).expect("checked");
    let bad_rmir_cert =
        lower(&terms, &masked_checked, Target::Main, "bad_rmir_mask").expect("builds");
    let Outcome::Refuted(cex) = decide_cold("bad_rmir_mask", &bad_rmir_cert) else {
        panic!("masked R-MIR shift count must be refuted");
    };
    let (fx_k, bx_k) = (cex_word(&cex, "x1"), cex_word(&cex, "y1"));
    assert!(
        fx_k >= 32 || bx_k >= 32,
        "counterexample count must have high bit set: fwd={fx_k}, bwd={bx_k}"
    );
    let fx: Vec<u32> = (0..5).map(|i| cex_word(&cex, &format!("x{i}"))).collect();
    let bx: Vec<u32> = (0..5).map(|i| cex_word(&cex, &format!("y{i}"))).collect();
    assert!(
        run(&checked, Dir::Forward, 4, 0, &fx) != run(&masked_checked, Dir::Forward, 4, 0, &fx)
            || run(&checked, Dir::Backward, 4, 0, &bx)
                != run(&masked_checked, Dir::Backward, 4, 0, &bx)
    );

    let masked_terms = CoreTerms {
        procs: terms.procs.clone(),
        prog: terms.prog.replacen(
            "EShlw{EVar{0n}, EVar{1n}}",
            "EShlw{EVar{0n}, EAnd{EVar{1n}, ELit{lit(31)}}}",
            1,
        ),
        vars: terms.vars,
    };
    assert_ne!(masked_terms.prog, terms.prog);
    let bad_core_mask =
        lower(&masked_terms, &checked, Target::Main, "bad_core_mask").expect("builds");
    let Outcome::Refuted(cex) = decide_cold("bad_core_mask", &bad_core_mask) else {
        panic!("masked core shift count must be refuted");
    };
    assert!(cex_word(&cex, "x1") >= 32 || cex_word(&cex, "y1") >= 32);

    let mut shr_rmir = module.clone();
    assert!(mutate_sar_to_shr(&mut shr_rmir));
    let shr_checked = wf::check(&shr_rmir).expect("checked");
    let bad_sar_rmir = lower(&terms, &shr_checked, Target::Main, "bad_sar_rmir").expect("builds");
    let Outcome::Refuted(cex) = decide_cold("bad_sar_rmir", &bad_sar_rmir) else {
        panic!("Sar->Shr in R-MIR must be refuted");
    };
    assert_ne!(
        (cex_word(&cex, "x0") | cex_word(&cex, "y0")) & 0x8000_0000,
        0
    );

    let bad_sar_terms = CoreTerms {
        procs: terms.procs.clone(),
        prog: terms.prog.replacen("ESarw{", "EShrw{", 1),
        vars: terms.vars,
    };
    let bad_sar_core =
        lower(&bad_sar_terms, &checked, Target::Main, "bad_sar_core").expect("builds");
    let Outcome::Refuted(cex) = decide_cold("bad_sar_core", &bad_sar_core) else {
        panic!("ESarw->EShrw in core terms must be refuted");
    };
    assert_ne!(
        (cex_word(&cex, "x0") | cex_word(&cex, "y0")) & 0x8000_0000,
        0
    );

    let bad_dir_terms = CoreTerms {
        procs: terms.procs.clone(),
        prog: terms.prog.replacen("EShlw{", "EShrw{", 1),
        vars: terms.vars,
    };
    let bad_dir_core =
        lower(&bad_dir_terms, &checked, Target::Main, "bad_dir_core").expect("builds");
    assert!(matches!(
        decide_cold("bad_dir_core", &bad_dir_core),
        Outcome::Refuted(_)
    ));

    let loop_src = "a k out i n\n\
                    procedure main\n\
                      from i == 0 do\n\
                        out ^= (a >> i) & 1;\n\
                        out ^= a >>$ k;\n\
                        i += 1\n\
                      loop\n\
                        skip\n\
                      until i == n\n";
    let lp = recant_syntax::parse(loop_src).expect("loop parses");
    let lt = recant_ast::lower::lower(&lp).expect("loop core terms");
    let lmod = recant_mir::lower::lower(&lp).expect("loop mir");
    let lm = wf::check(&lmod).expect("loop wf");
    let lsim = lower_sim(&lt, &lm, Target::Main, "wshift_loop_sim").expect("loop sim");
    assert_eq!(decide_cold("wshift_loop_sim", &lsim), Outcome::Proved);
}

fn core_smt_runs(
    core: &core_terms::Core,
    term: &core_terms::Stmt,
    starts: &[Vec<u32>],
) -> Vec<Run> {
    let mut s = Script::new();
    let x: Vec<String> = (0..core.vars)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let o = core_exec::run(
        &mut s,
        core,
        (64, 16),
        term,
        core_exec::Out::start(x.clone()),
    )
    .expect("core_exec encodes");
    let mut names = vec![s.define("ok", Sort::Bool, &o.ok)];
    names.extend(o.store.iter().map(|w| s.define("o", Sort::Bv(32), w)));
    let mut q = s.text().to_string();
    for st in starts {
        q.push_str("(push 1)\n");
        for (xi, v) in x.iter().zip(st) {
            q.push_str(&format!("(assert {})\n", eq(xi, &lit(32, u64::from(*v)))));
        }
        q.push_str(&format!(
            "(check-sat)\n(get-value ({}))\n(pop 1)\n",
            names.join(" ")
        ));
    }
    let ans = z3().run_for(&q, solver::LONG_RLIMIT).expect("Z3 answers");
    let rs = responses(&ans.stdout).expect("SMT responses");
    rs.chunks(2)
        .map(|pair| {
            let [Response::Status(sat), Response::Values(vals)] = pair else {
                panic!("unexpected SMT response: {pair:?}");
            };
            assert_eq!(sat, "sat");
            assert!(matches!(vals[0].1, Val::Bool(true)));
            Run::Ok(
                vals[1..]
                    .iter()
                    .map(|(_, v)| match v {
                        Val::Bv(w) => *w as u32,
                        Val::Bool(_) => panic!("expected word"),
                    })
                    .collect(),
            )
        })
        .collect()
}

#[test]
#[ignore = "needs Bend 2 and Z3 (scripts/smt/setup.sh)"]
fn opt_in_word_shifts_agree_across_bend_rmir_pisat_and_z3() {
    let core_bend = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    let src = "a k hi lo sgn\n\
               procedure main\n\
                 hi ^= a << k;\n\
                 lo ^= a >> k;\n\
                 sgn ^= a >>$ k\n";
    let parsed = recant_syntax::parse(src).expect("parses");
    let terms = recant_ast::lower::lower(&parsed).expect("core terms");
    let core = core_terms::read(&terms).expect("core read");
    let module = recant_mir::lower::lower(&parsed).expect("R-MIR");
    let checked = wf::check(&module).expect("checked");
    let compiled = recant_backend::compile(&checked).expect("PISA-T compiles");

    let starts: Vec<Vec<u32>> = [0u32, 1, 15, 31, 32, 33, u32::MAX]
        .into_iter()
        .flat_map(|k| {
            [
                vec![3_420_000, k, 4_294_955_896, 4_294_966_996, 104],
                vec![4_239_033_680, k, 900, 500, 4_294_967_161],
                vec![0x8000_0001, k, 0x1234_5678, 0xdead_beef, 0x5555_aaaa],
                vec![0x7fff_ffff, k, 1, 2, 3],
            ]
        })
        .collect();

    let execs: Vec<Exec> = starts
        .iter()
        .map(|s| Exec {
            procs: terms.procs.clone(),
            prog: terms.prog.clone(),
            inverse: false,
            and_back: true,
            fuel: 4,
            budget: 0,
            start: s.clone(),
            vars: terms.vars,
        })
        .collect();
    let bend = exec_all(&core_bend, &execs, "recant-smt-word-shifts-4way").expect("Bend 2");
    let z3_fwd = core_smt_runs(&core, &core.main, &starts);
    let ends: Vec<Vec<u32>> = z3_fwd
        .iter()
        .map(|o| match o {
            Run::Ok(ws) => ws.clone(),
            Run::Stop(w) => panic!("stopped: {w}"),
        })
        .collect();
    let z3_bwd = core_smt_runs(&core, &inv(&core.main), &ends);

    for (i, s) in starts.iter().enumerate() {
        let rmir_fwd = run(&checked, Dir::Forward, 64, 16, s).expect("R-MIR fwd");
        let rmir_bwd = run(&checked, Dir::Backward, 64, 16, &rmir_fwd).expect("R-MIR bwd");
        let pisa_fwd = compiled.run(compiled.load(s, EmuDir::Forward), 10_000_000);
        let pisa_bwd = compiled.run(compiled.load(&rmir_fwd, EmuDir::Backward), 10_000_000);
        assert_eq!(rmir_bwd, *s, "R-MIR roundtrip {s:?}");
        assert_eq!(
            pisa_fwd,
            EmuOutcome::Done(rmir_fwd.clone()),
            "PISA-T fwd {s:?}"
        );
        assert_eq!(pisa_bwd, EmuOutcome::Done(s.clone()), "PISA-T bwd {s:?}");
        assert_eq!(bend[i][0], Run::Ok(rmir_fwd.clone()), "Bend fwd {s:?}");
        assert_eq!(bend[i][1], Run::Ok(s.clone()), "Bend bwd {s:?}");
        assert_eq!(z3_fwd[i], Run::Ok(rmir_fwd), "Z3 fwd {s:?}");
        assert_eq!(z3_bwd[i], Run::Ok(s.clone()), "Z3 bwd {s:?}");
    }
}

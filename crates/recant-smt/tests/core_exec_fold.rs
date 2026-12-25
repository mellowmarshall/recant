#![doc = "Folding, iterative loop unrolling, and soundness tests for core_exec."]

#[cfg(feature = "opt-in")]
use recant_ast::corebend::{Exec as BendExec, exec_all};
#[cfg(feature = "opt-in")]
use recant_ast::lower::CoreTerms;
#[cfg(feature = "opt-in")]
use recant_ast::runs::Outcome as Run;
use recant_smt::core_exec::{self, Out};
#[cfg(feature = "opt-in")]
use recant_smt::core_terms;
use recant_smt::core_terms::{Bin, Core, Exp, Form, Op, Stmt};
use recant_smt::core_word;
use recant_smt::machine::{self, Code, Mem};
#[cfg(feature = "opt-in")]
use recant_smt::model::{Response, Val, responses};
#[cfg(feature = "opt-in")]
use recant_smt::smtlib::eq;
use recant_smt::smtlib::{Script, Sort, lit};
#[cfg(feature = "opt-in")]
use recant_smt::solver::{self, Z3};
use recant_smt::spec_cert::spec;
use recant_syntax::contracts;

#[test]
fn constant_folding_matches_32bit_core_semantics() {
    let l = |v: u32| Box::new(Exp::Lit(v));
    let w = |v: u32| lit(32, u64::from(v));
    let empty: Vec<String> = Vec::new();

    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Add, l(u32::MAX), l(1)), &empty),
        Some(w(0))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Sub, l(0), l(1)), &empty),
        Some(w(u32::MAX))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Mul, l(0x8000_0001), l(3)), &empty),
        Some(w(0x8000_0003))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Xor, l(0xAA55_00FF), l(0xFF00_55AA)), &empty),
        Some(w(0x5555_5555))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::And, l(0xF0F0_0F0F), l(0x0FF0_F00F)), &empty),
        Some(w(0x00F0_000F))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Or, l(0xF000_000F), l(0x0F00_00F0)), &empty),
        Some(w(0xFF00_00FF))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Eq, l(7), l(7)), &empty),
        Some(w(1))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Eq, l(7), l(8)), &empty),
        Some(w(0))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Lt, l(0x8000_0000), l(0)), &empty),
        Some(w(0))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Lt, l(0), l(0x8000_0000)), &empty),
        Some(w(1))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Lt, l(u32::MAX), l(0)), &empty),
        Some(w(0))
    );
    assert_eq!(core_word::eval(&Exp::Not(l(0)), &empty), Some(w(1)));
    assert_eq!(core_word::eval(&Exp::Not(l(42)), &empty), Some(w(0)));

    for count in [0u32, 1, 31, 32, 33, u32::MAX] {
        for input in [0u32, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF] {
            let shl_expect = input.checked_shl(count).unwrap_or(0);
            let shr_expect = input.checked_shr(count).unwrap_or(0);
            let sar_expect = ((input as i32) >> count.min(31)) as u32;
            assert_eq!(
                core_word::eval(&Exp::Bin(Bin::Shl, l(input), l(count)), &empty),
                Some(w(shl_expect)),
                "shl {input:#x} << {count}"
            );
            assert_eq!(
                core_word::eval(&Exp::Bin(Bin::Shr, l(input), l(count)), &empty),
                Some(w(shr_expect)),
                "shr {input:#x} >> {count}"
            );
            assert_eq!(
                core_word::eval(&Exp::Bin(Bin::Sar, l(input), l(count)), &empty),
                Some(w(sar_expect)),
                "sar {input:#x} >>$ {count}"
            );
        }
    }

    assert_eq!(
        core_word::apply(Op::Rotl, &w(0x8000_0001), &w(1)),
        w(0x0000_0003)
    );
    assert_eq!(
        core_word::apply(Op::Rotr, &w(0x8000_0001), &w(1)),
        w(0xC000_0000)
    );
    assert_eq!(
        core_word::apply(Op::Rotl, &w(0x1234_5678), &w(33)),
        w(0x1234_5678u32.rotate_left(1))
    );
    assert_eq!(
        core_word::apply(Op::Rotr, &w(0x1234_5678), &w(33)),
        w(0x1234_5678u32.rotate_right(1))
    );

    let sym = vec!["x".to_string()];
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Shl, Box::new(Exp::Var(0)), l(0)), &sym),
        Some("x".to_string())
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Shr, Box::new(Exp::Var(0)), l(0)), &sym),
        Some("x".to_string())
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Sar, Box::new(Exp::Var(0)), l(0)), &sym),
        Some("x".to_string())
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Shl, Box::new(Exp::Var(0)), l(32)), &sym),
        Some(w(0))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Shr, Box::new(Exp::Var(0)), l(33)), &sym),
        Some(w(0))
    );
    assert_eq!(
        core_word::eval(&Exp::Bin(Bin::Sar, Box::new(Exp::Var(0)), l(32)), &sym),
        Some("((_ sign_extend 31) ((_ extract 31 31) x))".to_string())
    );
    assert_eq!(
        core_word::eval(
            &Exp::Bin(Bin::Sar, Box::new(Exp::Var(0)), l(u32::MAX)),
            &sym
        ),
        Some("((_ sign_extend 31) ((_ extract 31 31) x))".to_string())
    );
}

#[test]
fn iterative_loop_unrolling_handles_65536_fuel_and_clears_symbolic_constants() {
    let loop_stmt = Stmt::Loop {
        a: Exp::Bin(Bin::Eq, Box::new(Exp::Var(0)), Box::new(Exp::Lit(0))),
        b: Box::new(Stmt::Upd(Op::Add, 0, Exp::Lit(1))),
        r: Box::new(Stmt::Skip),
        c: Exp::Bin(Bin::Eq, Box::new(Exp::Var(0)), Box::new(Exp::Lit(5))),
        form: Form {
            k: 0,
            inverted: false,
        },
    };
    let core = Core {
        vars: 1,
        procs: Vec::new(),
        main: loop_stmt.clone(),
    };
    let mut s = Script::new();
    let out = core_exec::run(
        &mut s,
        &core,
        (65_536, 65_536),
        &loop_stmt,
        Out::start(vec![lit(32, 0)]),
    )
    .expect("iterative unroll handles 65536 fuel without stack overflow");
    assert_eq!(out.ok, "true");
    assert_eq!(out.store[0], lit(32, 5));

    let sym_if = Stmt::If {
        c: Exp::Var(0),
        t: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(1))),
        f: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(2))),
        d: Exp::Var(0),
        form: Form {
            k: 0,
            inverted: false,
        },
    };
    let core_if = Core {
        vars: 2,
        procs: Vec::new(),
        main: sym_if.clone(),
    };
    let mut s_if = Script::new();
    let x0 = s_if.declare("x0", Sort::Bv(32));
    let out_if = core_exec::run(
        &mut s_if,
        &core_if,
        (4, 0),
        &sym_if,
        Out::start(vec![x0.clone(), lit(32, 0)]),
    )
    .expect("symbolic if encodes");
    assert!(
        !out_if.store[1].starts_with("(_ bv"),
        "disagreeing branches must clear constant: {}",
        out_if.store[1]
    );

    let same_if = Stmt::If {
        c: Exp::Var(0),
        t: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(7))),
        f: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(7))),
        d: Exp::Var(0),
        form: Form {
            k: 0,
            inverted: false,
        },
    };
    let core_same = Core {
        vars: 2,
        procs: Vec::new(),
        main: same_if.clone(),
    };
    let mut s_same = Script::new();
    let x0 = s_same.declare("x0", Sort::Bv(32));
    let out_same = core_exec::run(
        &mut s_same,
        &core_same,
        (4, 0),
        &same_if,
        Out::start(vec![x0, lit(32, 0)]),
    )
    .expect("agreeing if encodes");
    assert_eq!(out_same.store[1], lit(32, 7));

    let mem_stmt = Stmt::Exch(0, Exp::Lit(0));
    let core_mem = Core {
        vars: 1,
        procs: Vec::new(),
        main: mem_stmt.clone(),
    };
    let mut s_mem = Script::new();
    let m = Mem {
        array: s_mem.declare("m", Sort::Mem),
        size: lit(32, 2),
    };
    let out_mem = core_exec::run(
        &mut s_mem,
        &core_mem,
        (4, 0),
        &mem_stmt,
        Out::with(vec![lit(32, 0)], vec![machine::live()], Some(m)),
    )
    .expect("mem exch encodes");
    assert_eq!(out_mem.ok, "true");
    assert!(
        !out_mem.store[0].starts_with("(_ bv"),
        "Exch from symbolic memory must clear constant"
    );

    let oob_stmt = Stmt::Exch(0, Exp::Lit(2));
    let core_oob = Core {
        vars: 1,
        procs: Vec::new(),
        main: oob_stmt.clone(),
    };
    let mut s_oob = Script::new();
    let m_oob = Mem {
        array: s_oob.declare("m", Sort::Mem),
        size: lit(32, 2),
    };
    let out_oob = core_exec::run(
        &mut s_oob,
        &core_oob,
        (4, 0),
        &oob_stmt,
        Out::with(vec![lit(32, 0)], vec![machine::live()], Some(m_oob)),
    )
    .expect("oob exch encodes");
    assert_eq!(out_oob.ok, "false");
    assert_eq!(out_oob.stop, Code::Mem.lit());

    let const_if_true = Stmt::If {
        c: Exp::Bin(Bin::Eq, Box::new(Exp::Var(0)), Box::new(Exp::Lit(0))),
        t: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(3))),
        f: Box::new(Stmt::Unburn(0)),
        d: Exp::Bin(Bin::Eq, Box::new(Exp::Var(1)), Box::new(Exp::Lit(3))),
        form: Form {
            k: 0,
            inverted: false,
        },
    };
    let core_ct = Core {
        vars: 2,
        procs: Vec::new(),
        main: const_if_true.clone(),
    };
    let mut s_ct = Script::new();
    let out_ct = core_exec::run(
        &mut s_ct,
        &core_ct,
        (4, 0),
        &const_if_true,
        Out::start(vec![lit(32, 0), lit(32, 0)]),
    )
    .expect("const-true if encodes");
    assert_eq!(out_ct.ok, "true");
    assert_eq!(out_ct.store[1], lit(32, 3));

    let const_if_bad_exit = Stmt::If {
        c: Exp::Bin(Bin::Eq, Box::new(Exp::Var(0)), Box::new(Exp::Lit(1))),
        t: Box::new(Stmt::Unburn(0)),
        f: Box::new(Stmt::Upd(Op::Add, 1, Exp::Lit(2))),
        d: Exp::Bin(Bin::Eq, Box::new(Exp::Var(1)), Box::new(Exp::Lit(2))),
        form: Form {
            k: 0,
            inverted: false,
        },
    };
    let core_bad_exit = Core {
        vars: 2,
        procs: Vec::new(),
        main: const_if_bad_exit.clone(),
    };
    let mut s_be = Script::new();
    let out_be = core_exec::run(
        &mut s_be,
        &core_bad_exit,
        (4, 0),
        &const_if_bad_exit,
        Out::start(vec![lit(32, 0), lit(32, 0)]),
    )
    .expect("const-false if with wrong exit encodes");
    assert_eq!(out_be.ok, "false");
    assert_eq!(out_be.stop, Code::Assert.lit());

    let core_call = Core {
        vars: 3,
        procs: vec![
            Stmt::Upd(Op::Add, 1, Exp::Lit(5)),
            Stmt::Upd(Op::Add, 2, Exp::Var(0)),
        ],
        main: Stmt::Seq(Box::new(Stmt::Call(0)), Box::new(Stmt::Call(1))),
    };
    let mut s_call = Script::new();
    let x0 = s_call.declare("x0", Sort::Bv(32));
    let out_call = core_exec::run(
        &mut s_call,
        &core_call,
        (4, 0),
        &core_call.main,
        Out::start(vec![x0, lit(32, 0), lit(32, 0)]),
    )
    .expect("call encodes");
    assert_eq!(out_call.ok, "true");
    assert_eq!(out_call.store[1], lit(32, 5));
    assert!(
        !out_call.store[2].starts_with("(_ bv"),
        "symbolic call update must clear constant: {}",
        out_call.store[2]
    );
}

#[test]
fn spec_cert_keeps_zero_slot_declarations_and_pre_assertions() {
    let src = "edition \"2027\"\n\
        a: u32\n\
        b: u32\n\
        #[budget(erased_bits <= 0)]\n\
        fn main()\n\
          ensures b == old(b) + 3\n\
        {\n\
          for i in 0..3 {\n\
            b += 1\n\
          }\n\
        }\n";
    let parsed = contracts::parse(src).expect("parses");
    let sub = parsed.subject(&parsed.contracts[0]).expect("subject");
    assert!(!sub.zero.is_empty());
    let cert = spec(&sub, "zero_slots", Some((16, 16)), None).expect("builds");
    for &i in &sub.zero {
        assert!(
            cert.query
                .contains(&format!("(declare-const x{i} (_ BitVec 32))"))
        );
        assert!(cert.query.contains(&format!("(= x{i} (_ bv0 32))")));
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 and Z3 (scripts/smt/setup.sh)"]
fn folded_concrete_shift_counts_agree_with_bend_and_z3() {
    let core_bend = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    let z3 = Z3::from_env().expect("Z3");
    let counts = [0u32, 1, 31, 32, 33, u32::MAX];
    let inputs = [0u32, 1, 0x7FFF_FFFF, 0x8000_0000, 0x8000_0001, 0xFFFF_FFFF];

    for count in counts {
        let terms = CoreTerms {
            procs: String::from("PNil{}"),
            prog: format!(
                "SSeq{{SUpd{{OXor{{}}, 1n, EShlw{{EVar{{0n}}, ELit{{lit({count})}}}}}}, \
                 SSeq{{SUpd{{OXor{{}}, 2n, EShrw{{EVar{{0n}}, ELit{{lit({count})}}}}}}, \
                 SUpd{{OXor{{}}, 3n, ESarw{{EVar{{0n}}, ELit{{lit({count})}}}}}}}}}}"
            ),
            vars: 4,
        };
        let core = core_terms::read(&terms).expect("core reads");
        let starts: Vec<Vec<u32>> = inputs.iter().map(|&a| vec![a, 0, 0, 0]).collect();

        let bend_execs: Vec<BendExec> = starts
            .iter()
            .map(|st| BendExec {
                procs: terms.procs.clone(),
                prog: terms.prog.clone(),
                inverse: false,
                and_back: false,
                fuel: 4,
                budget: 0,
                start: st.clone(),
                vars: terms.vars,
            })
            .collect();
        let bend_out = exec_all(
            &core_bend,
            &bend_execs,
            &format!("recant-smt-fold-shifts-{count}"),
        )
        .expect("Bend 2");

        let mut s = Script::new();
        let x0 = s.declare("x0", Sort::Bv(32));
        let start = Out::start(vec![x0.clone(), lit(32, 0), lit(32, 0), lit(32, 0)]);
        let o = core_exec::run(&mut s, &core, (4, 0), &core.main, start).expect("core_exec");
        let names: Vec<String> = o
            .store
            .iter()
            .map(|w| s.define("o", Sort::Bv(32), w))
            .collect();
        let mut q = s.text().to_string();
        for &a in &inputs {
            q.push_str(&format!(
                "(push 1)\n(assert {})\n(check-sat)\n(get-value ({}))\n(pop 1)\n",
                eq(&x0, &lit(32, u64::from(a))),
                names.join(" ")
            ));
        }
        let ans = z3.run_for(&q, solver::LONG_RLIMIT).expect("Z3 runs");
        let rs = responses(&ans.stdout).expect("responses");
        for (idx, pair) in rs.chunks(2).enumerate() {
            let [Response::Status(sat), Response::Values(vals)] = pair else {
                panic!("unexpected response: {pair:?}");
            };
            assert_eq!(sat, "sat");
            let got: Vec<u32> = vals
                .iter()
                .map(|(_, v)| match v {
                    Val::Bv(w) => *w as u32,
                    Val::Bool(_) => panic!("expected bv"),
                })
                .collect();
            assert_eq!(
                Run::Ok(got),
                bend_out[idx][0],
                "count={count}, input={:#x}",
                inputs[idx]
            );
        }
    }
}

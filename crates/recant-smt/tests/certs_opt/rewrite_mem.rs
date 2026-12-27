use crate::proof_helpers::prove_all;
use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::{BinOp, Block, Dir, Expr, Instr, Link, MemOp, Module, Proc, UpdateOp, Value};
use recant_mir::wf;
use recant_smt::cert::{self, Outcome};
use recant_smt::rewrite_cert::rewrite;
use std::sync::Arc;

fn lower_src(src: &str) -> Module {
    recant_mir::lower::lower(&recant_syntax::parse_checked(src).expect("parses")).expect("lowers")
}

fn has_mem(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Mem { .. }))
}

fn bump_first_mem(m: &Module, target: MemOp) -> Module {
    let mut out = m.clone();
    let mut hit = false;
    'outer: for p in out.procs.iter_mut().chain([&mut out.main]) {
        for b in &mut p.blocks {
            if b.body
                .iter()
                .any(|i| matches!(i, Instr::Mem { op, .. } if *op == target))
            {
                for i in &mut Arc::make_mut(b).body {
                    if let Instr::Mem { op, addr, .. } = i
                        && *op == target
                    {
                        *addr =
                            Expr::Bin(BinOp::Xor, Box::new(addr.clone()), Box::new(Expr::Lit(1)));
                        hit = true;
                        break 'outer;
                    }
                }
            }
        }
    }
    assert!(hit, "missing {target:?}");
    out
}

fn borrow_fault_pair() -> (Module, Module) {
    let mk = |body: Vec<Instr>, tail: Vec<Value>| Module {
        vars: vec!["x".into(), "t".into()],
        procs: vec![Proc {
            name: "p".into(),
            borrowed: vec![0],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body,
                tail: Link::Ends(tail.into()),
            })],
        }],
        main: Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![],
                tail: Link::Ends(vec![Value(0), Value(1)].into()),
            })],
        },
    };
    let mem = Instr::Mem {
        op: MemOp::Xor,
        dst: Value(2),
        src: Value(1),
        addr: Expr::Val(Value(0)),
    };
    let upd = Instr::Update {
        op: UpdateOp::Add,
        dst: Value(3),
        src: Value(0),
        e: Expr::Lit(1),
    };
    (
        mk(vec![mem.clone()], vec![Value(0), Value(2)]),
        mk(vec![mem, upd], vec![Value(3), Value(2)]),
    )
}

#[test]
fn memory_blocks_without_flags_use_bidirectional_certs_without_module_churn() {
    let fir = lower_src(include_str!("../../../../spec/lang/examples/scoped/fir.rc"));
    let fir_opt = recant_opt::pipeline::optimize(&fir).0;
    let cs = rewrite(
        &wf::check(&fir).unwrap(),
        &wf::check(&fir_opt).unwrap(),
        "fir",
    )
    .unwrap();
    assert_eq!(cs.len(), 3);
    assert!(
        cs[0].query.starts_with("(set-logic QF_BV)\n") && !cs[0].query.contains("park_checked")
    );
    assert!(
        cs[1].query.starts_with("(set-logic QF_ABV)\n") && cs[1].query.contains("park_checked")
    );
    assert!(
        cs[2].name.ends_with(" backward")
            && cs[2].query.starts_with("(set-logic QF_ABV)\n")
            && cs[2].query.contains("park_checked")
    );

    let mut pure_before = fir.clone();
    for b in &mut pure_before.main.blocks {
        if has_mem(b) {
            for i in &mut Arc::make_mut(b).body {
                if let Instr::Mem { dst, src, .. } = i {
                    *i = Instr::Update {
                        op: UpdateOp::Xor,
                        dst: *dst,
                        src: *src,
                        e: Expr::Lit(0),
                    };
                }
            }
        }
    }
    let mut pure_after = pure_before.clone();
    let idx = fir
        .main
        .blocks
        .iter()
        .zip(&fir_opt.main.blocks)
        .position(|(x, y)| x != y && !has_mem(x))
        .expect("non-mem block");
    pure_after.main.blocks[idx] = fir_opt.main.blocks[idx].clone();
    let pure_cs = rewrite(
        &wf::check(&pure_before).unwrap(),
        &wf::check(&pure_after).unwrap(),
        "fir",
    )
    .unwrap();
    assert_eq!(pure_cs.len(), 1);
    assert_eq!(cs[0].query, pure_cs[0].query);

    let rfl = lower_src(include_str!(
        "../../../../spec/lang/ed2027/runtime_for_loops.rc"
    ));
    let rfl_opt = recant_opt::pipeline::optimize(&rfl).0;
    let (mut mem_b, mut plain_b) = (0usize, 0usize);
    for (p, q) in rfl
        .procs
        .iter()
        .chain([&rfl.main])
        .zip(rfl_opt.procs.iter().chain([&rfl_opt.main]))
    {
        for (x, y) in p.blocks.iter().zip(&q.blocks) {
            if x != y {
                if has_mem(x) || has_mem(y) {
                    mem_b += 1;
                } else {
                    plain_b += 1;
                }
            }
        }
    }
    assert!(mem_b > 0 && plain_b > 0);
    let rfl_cs = rewrite(
        &wf::check(&rfl).unwrap(),
        &wf::check(&rfl_opt).unwrap(),
        "rfl",
    )
    .unwrap();
    assert_eq!(rfl_cs.len(), plain_b + 2 * mem_b);
    assert_eq!(
        rfl_cs
            .iter()
            .filter(|c| c.name.ends_with(" backward"))
            .count(),
        mem_b
    );
    assert_eq!(
        rfl_cs
            .iter()
            .filter(|c| c.query.starts_with("(set-logic QF_BV)\n"))
            .count(),
        plain_b
    );
    assert_eq!(
        rfl_cs
            .iter()
            .filter(|c| c.query.starts_with("(set-logic QF_ABV)\n"))
            .count(),
        2 * mem_b
    );

    let with_mem = lower_src("i t\nprocedure main\n  t <=> m[i]; t <=> m[i]\n");
    let no_mem = lower_src("i t\nprocedure main\n  skip\n");
    let (wm, nm) = (wf::check(&with_mem).unwrap(), wf::check(&no_mem).unwrap());
    for (tag, a, b) in [("drop-mem", &wm, &nm), ("add-mem", &nm, &wm)] {
        let one_sided = rewrite(a, b, tag).unwrap();
        assert_eq!(one_sided.len(), 2, "{tag}");
        assert!(one_sided[0].query.starts_with("(set-logic QF_ABV)\n"));
        assert!(one_sided[1].name.ends_with(" backward"));
    }

    let (bf, af) = borrow_fault_pair();
    let (cb, ca) = (wf::check(&bf).unwrap(), wf::check(&af).unwrap());
    assert!(
        rewrite(&cb, &ca, "borrow-after")
            .unwrap_err()
            .to_string()
            .contains("park-flag check finds a fault in the rewritten module")
    );
    assert!(
        rewrite(&ca, &cb, "borrow-before")
            .unwrap_err()
            .to_string()
            .contains("park-flag check finds a fault in the first module")
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn memory_block_rewrites_without_flags_prove_both_ways_and_corrupt_ones_are_refuted() {
    let solver = z3();
    let fir_src = include_str!("../../../../spec/lang/examples/scoped/fir.rc");
    let fir = lower_src(fir_src);
    let fir_opt = recant_opt::pipeline::optimize(&fir).0;
    let fir_cs = rewrite(
        &wf::check(&fir).unwrap(),
        &wf::check(&fir_opt).unwrap(),
        "fir",
    )
    .unwrap();
    assert_eq!(prove_all("rewrite-fir", &fir_cs, &|_, _| String::new()), 3);

    let rfl = lower_src(include_str!(
        "../../../../spec/lang/ed2027/runtime_for_loops.rc"
    ));
    let rfl_opt = recant_opt::pipeline::optimize(&rfl).0;
    let rfl_cs = rewrite(
        &wf::check(&rfl).unwrap(),
        &wf::check(&rfl_opt).unwrap(),
        "rfl",
    )
    .unwrap();
    assert_eq!(
        prove_all("rewrite-rfl", &rfl_cs, &|_, _| String::new()),
        rfl_cs.len()
    );

    let refute_both = |tag: &str, a: &Module, b: &Module, fb: (u32, u32), start: &[u32]| {
        let (ca, cb) = (wf::check(a).unwrap(), wf::check(b).unwrap());
        let cs = rewrite(&ca, &cb, tag).unwrap();
        assert_eq!(cs.len(), 2, "{tag}");
        for c in &cs {
            let v = cert::prove(&solver, c).expect("decided");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{}: {:?}",
                c.name,
                v.outcome
            );
        }
        assert_ne!(
            run(&ca, Dir::Forward, fb.0, fb.1, start),
            run(&cb, Dir::Forward, fb.0, fb.1, start),
            "{tag}"
        );
    };

    refute_both(
        "fir-addr",
        &fir,
        &bump_first_mem(&fir, MemOp::Exch),
        (64, 3),
        &[0, 0, 0, 1, 2, 3, 4],
    );
    let bad_upd = lower_src(&fir_src.replace("y += t * (i + 1);", "y += t * (i + 2);"));
    refute_both("fir-upd", &fir, &bad_upd, (64, 3), &[0, 0, 0, 1, 2, 3, 4]);
    let rfl_start = vec![0u32; rfl.vars.len() + 8];
    refute_both(
        "rfl-addr",
        &rfl,
        &bump_first_mem(&rfl, MemOp::Xor),
        (4096, 4096),
        &rfl_start,
    );
    let pair_exch = lower_src("i t\nprocedure main\n  t <=> m[i]; t <=> m[i]\n");
    let pair_xor = lower_src("i t\nprocedure main\n  t ^= m[i]; t ^= m[i]\n");
    let skip_mod = lower_src("i t\nprocedure main\n  skip\n");
    refute_both("drop-exch", &pair_exch, &skip_mod, (8, 8), &[0, 0]);
    refute_both("add-xor", &skip_mod, &pair_xor, (8, 8), &[0, 0]);
}

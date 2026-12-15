#![doc = "Incremental rewrite certification parity, fallback, and adversarial tests (#1926)."]

use recant_mir::ir::{
    BinOp, Block, Dir, Expr, FlagOp, Instr, Link, MemOp, Module, Proc, UpdateOp, Value,
};
use recant_mir::{lower, wf};
use recant_opt::pipeline::optimize_checked;
use recant_smt::cert::Certificate;
use recant_smt::cert_cache::Cache;
use recant_smt::rewrite_cert::{ParkPath, Session, StepError, rewrite};
use recant_smt::solver::ATTEMPT_RLIMIT;
use std::path::PathBuf;
use std::sync::Arc;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_file(rel: &str) -> Module {
    let path = repo_root().join(rel);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let prog =
        recant_syntax::parse_file_checked(&path, &src).unwrap_or_else(|d| panic!("{rel}: {d:?}"));
    lower::lower(&prog).unwrap_or_else(|e| panic!("{rel}: {e:?}"))
}

fn lower_src(src: &str) -> Module {
    let prog = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("{src}: {d:?}"));
    lower::lower(&prog).unwrap_or_else(|e| panic!("{src}: {e:?}"))
}

fn assert_certs_identical(tag: &str, inc: &[Certificate], full: &[Certificate]) {
    let cache = Cache::at(std::path::Path::new("parity-cache"), "pin");
    assert_eq!(inc.len(), full.len(), "{tag}: certificate count mismatch");
    for (i, (a, b)) in inc.iter().zip(full).enumerate() {
        assert_eq!(a.name, b.name, "{tag} cert {i}: name");
        assert_eq!(a.claim, b.claim, "{tag} cert {i}: claim");
        assert_eq!(a.inputs, b.inputs, "{tag} cert {i}: inputs");
        assert_eq!(a.query, b.query, "{tag} cert {i}: SMT-LIB2 query");
        assert_eq!(
            cache.key(&a.query, ATTEMPT_RLIMIT),
            cache.key(&b.query, ATTEMPT_RLIMIT),
            "{tag} cert {i}: cache key"
        );
    }
}

fn full_rewrite(before: &Module, after: &Module, name: &str) -> Result<Vec<Certificate>, String> {
    let a = wf::check(before).map_err(|e| format!("before: {e:?}"))?;
    let b = wf::check(after).map_err(|e| format!("after: {e:?}"))?;
    rewrite(&a, &b, name).map_err(|e| e.to_string())
}

fn bump_first_lit_in_proc(p: &mut Proc) -> bool {
    fn bump(e: &mut Expr) -> bool {
        match e {
            Expr::Lit(k) => {
                *k = k.wrapping_add(1);
                true
            }
            Expr::Bin(_, a, b) => bump(a) || bump(b),
            Expr::Not(a) | Expr::Shift(_, a, _) => bump(a),
            Expr::Wide(_, args) => args.iter_mut().any(bump),
            Expr::Val(_) => false,
        }
    }
    p.blocks
        .iter_mut()
        .map(Arc::make_mut)
        .flat_map(|b| &mut b.body)
        .any(|i| match i {
            Instr::Update { e, .. } => bump(e),
            _ => false,
        })
}

fn mk_module(vars: &[&str], procs: Vec<Proc>, main: Proc) -> Module {
    Module {
        vars: vars.iter().map(|s| (*s).to_owned()).collect(),
        procs,
        main,
    }
}

#[test]
fn showcases_and_parked_programs_match_full_rewrite_byte_for_byte() {
    let cases = [
        ("checksum_showcase", "spec/lang/ed2027/checksum_showcase.rc"),
        ("matrix_showcase", "spec/lang/ed2027/matrix_showcase.rc"),
        ("galois_showcase", "spec/lang/ed2027/galois_showcase.rc"),
        ("sponge_showcase", "spec/lang/ed2027/sponge_showcase.rc"),
        ("sort_showcase", "spec/lang/ed2027/sort_showcase.rc"),
        ("cipher_showcase", "spec/lang/ed2027/cipher_showcase.rc"),
        ("number_showcase", "spec/lang/ed2027/number_showcase.rc"),
        ("filter_showcase", "spec/lang/ed2027/filter_showcase.rc"),
        ("bignum_showcase", "spec/lang/ed2027/bignum_showcase.rc"),
        ("pid_struct", "spec/lang/examples/scoped/pid_struct.rc"),
        ("fir", "spec/lang/examples/scoped/fir.rc"),
        ("park_wake", "spec/lang/examples/memory/park_wake.rc"),
    ];

    recant_smt::cert_par::each(&cases, |&(label, rel)| {
        let m = load_file(rel);
        let mut session = Session::new();
        let mut step_idx = 0usize;
        let mut local_hits = 0usize;
        let mut park_inc_hits = 0usize;
        let sample_heavy = matches!(
            label,
            "filter_showcase"
                | "bignum_showcase"
                | "number_showcase"
                | "cipher_showcase"
                | "sort_showcase"
        );

        let (opt_mod, _) = optimize_checked(&m, &mut |before, after| {
            let step = session
                .prepare(before, after, "--opt")
                .unwrap_or_else(|e| panic!("{label} step {step_idx}: {e:?}"));
            let stats = step.stats();
            if step_idx == 0 {
                assert!(!stats.base_hit, "{label}: step 0 is cold");
            } else {
                assert!(stats.base_hit, "{label} step {step_idx}: expected base hit");
            }
            if matches!(stats.wf_path, wf::Path::Local(n) if n > 0) {
                local_hits += 1;
            }
            if stats.park_path == ParkPath::Incremental {
                park_inc_hits += 1;
            }
            if !sample_heavy || step_idx < 5 || step_idx.is_multiple_of(16) {
                let full = full_rewrite(before, after, "--opt").expect("full rewrite");
                assert_certs_identical(&format!("{label} step {step_idx}"), step.certs(), &full);
            }
            session.commit(step);
            step_idx += 1;
            true
        });

        let whole_full = full_rewrite(&m, &opt_mod, "whole").expect("whole full");
        let mut fresh = Session::new();
        let whole_step = fresh.prepare(&m, &opt_mod, "whole").expect("whole inc");
        assert_certs_identical(&format!("{label} whole"), whole_step.certs(), &whole_full);

        if label == "pid_struct" {
            assert!(step_idx >= 10 && local_hits == step_idx, "{label}");
            assert!(
                park_inc_hits > 0,
                "{label}: expected incremental park checks"
            );
        }
        if label == "checksum_showcase" || label == "filter_showcase" {
            assert!(step_idx > 0 && local_hits == step_idx, "{label}");
        }
    });
}

#[test]
fn rejected_candidate_does_not_advance_session_or_kept() {
    let m = load_file("spec/lang/examples/linear_layer.rc");
    let mut session = Session::new();
    let mut tested = 0usize;

    let (kept, _) = optimize_checked(&m, &mut |before, after| {
        let mut wrong = after.clone();
        assert!(bump_first_lit_in_proc(&mut wrong.main));

        let bad_step = session
            .prepare(before, &wrong, "--opt")
            .expect("wrong candidate prepares");
        let full_wrong = full_rewrite(before, &wrong, "--opt").expect("full wrong");
        assert_certs_identical("wrong candidate", bad_step.certs(), &full_wrong);
        drop(bad_step);

        let good_step = session
            .prepare(before, after, "--opt")
            .expect("valid candidate prepares");
        assert!(
            good_step.stats().base_hit,
            "rejected candidate must keep baseline anchored"
        );
        assert!(matches!(good_step.stats().wf_path, wf::Path::Local(1)));
        let full_good = full_rewrite(before, after, "--opt").expect("full good");
        assert_certs_identical("good after rejected", good_step.certs(), &full_good);

        let stale_step = session
            .prepare(before, &wrong, "--opt")
            .expect("stale step");
        session.commit(good_step);
        session.commit(stale_step);

        let verify_anchor = session
            .prepare(after, after, "--opt")
            .expect("anchored at after");
        assert!(
            verify_anchor.stats().base_hit,
            "stale commit must not overwrite committed baseline"
        );
        tested += 1;
        true
    });

    assert!(tested > 0 && kept != m);
}

#[test]
fn ill_formed_and_lifetime_violating_rewrites_refused_identically() {
    let base = lower_src("a b c\nprocedure main\n  if a then b += 1 else b += 2 fi a;\n  c += 1\n");
    let mut session = Session::new();
    let init = session.prepare(&base, &base, "--opt").expect("init");
    session.commit(init);

    let block0_val = base.main.blocks[0].head.values().at(0);
    let mut dup_ssa = base.clone();
    let last = dup_ssa.main.blocks.len() - 1;
    let b = Arc::make_mut(&mut dup_ssa.main.blocks[last]);
    let src = b.head.values().at(2);
    b.body.insert(
        0,
        Instr::Update {
            op: UpdateOp::Add,
            dst: block0_val,
            src,
            e: Expr::Lit(1),
        },
    );
    assert!(wf::check(&dup_ssa).is_err());
    assert!(matches!(
        session.prepare(&base, &dup_ssa, "--opt"),
        Err(StepError::AfterWf(_))
    ));

    let mut unconsumed = base.clone();
    let b = Arc::make_mut(&mut unconsumed.main.blocks[last]);
    b.body.push(Instr::Update {
        op: UpdateOp::Add,
        dst: Value(9999),
        src,
        e: Expr::Lit(1),
    });
    assert!(wf::check(&unconsumed).is_err());
    assert!(matches!(
        session.prepare(&base, &unconsumed, "--opt"),
        Err(StepError::AfterWf(_))
    ));

    let mut self_read = base.clone();
    let b = Arc::make_mut(&mut self_read.main.blocks[last]);
    if let Some(Instr::Update { src: s, e, .. }) = b.body.first_mut() {
        *e = Expr::Val(*s);
    }
    assert!(wf::check(&self_read).is_err());
    assert!(matches!(
        session.prepare(&base, &self_read, "--opt"),
        Err(StepError::AfterWf(_))
    ));

    let mut valid = base.clone();
    let b = Arc::make_mut(&mut valid.main.blocks[last]);
    if let Some(Instr::Update { e, .. }) = b.body.first_mut() {
        *e = Expr::Lit(2);
    }
    let step = session
        .prepare(&base, &valid, "--opt")
        .expect("valid after ill-formed refusals");
    assert!(step.stats().base_hit);
    assert_eq!(step.stats().wf_path, wf::Path::Local(1));
    assert_certs_identical(
        "valid after ill-formed",
        step.certs(),
        &full_rewrite(&base, &valid, "--opt").expect("full"),
    );
}

#[test]
fn park_faulting_recursive_and_summary_changing_rewrites() {
    let ok_park = lower_src("a b c\nprocedure main\n  park b;\n  c += 1;\n  wake b;\n  a += b\n");
    let bad_park = lower_src("a b c\nprocedure main\n  park b;\n  c += 1;\n  a += b;\n  wake b\n");
    let ok_park2 = lower_src("a b c\nprocedure main\n  park b;\n  c += 2;\n  wake b;\n  a += b\n");

    let mut session = Session::new();
    let s1 = session.prepare(&ok_park, &ok_park2, "--opt").expect("ok");
    assert_eq!(s1.stats().park_path, ParkPath::Full);
    session.commit(s1);

    let full_err = full_rewrite(&ok_park2, &bad_park, "--opt").expect_err("park fault");
    let inc_err = match session.prepare(&ok_park2, &bad_park, "--opt") {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected Encode error, got {}", other.is_ok()),
    };
    assert_eq!(inc_err, full_err);

    let ok_park3 = lower_src("a b c\nprocedure main\n  park b;\n  c += 3;\n  wake b;\n  a += b\n");
    let s2 = session.prepare(&ok_park2, &ok_park3, "--opt").expect("ok3");
    assert!(s2.stats().base_hit);
    assert_eq!(s2.stats().park_path, ParkPath::Incremental);
    assert_certs_identical(
        "warm park main",
        s2.certs(),
        &full_rewrite(&ok_park2, &ok_park3, "--opt").expect("full"),
    );

    let leaf = Proc {
        name: "leaf".into(),
        borrowed: vec![1],
        blocks: vec![Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![Instr::Update {
                op: UpdateOp::Add,
                dst: Value(2),
                src: Value(0),
                e: Expr::Val(Value(1)),
            }],
            tail: Link::Ends(vec![Value(2), Value(1)].into()),
        })],
    };
    let rec = Proc {
        name: "rec".into(),
        borrowed: vec![],
        blocks: vec![Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![Instr::Call {
                dir: Dir::Forward,
                proc: 1,
                args: vec![Value(0), Value(1)].into(),
                results: vec![Value(2), Value(3)].into(),
            }],
            tail: Link::Ends(vec![Value(2), Value(3)].into()),
        })],
    };
    let caller_of_rec = Proc {
        name: "calls_rec".into(),
        borrowed: vec![],
        blocks: vec![Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![Instr::Call {
                dir: Dir::Forward,
                proc: 1,
                args: vec![Value(0), Value(1)].into(),
                results: vec![Value(2), Value(3)].into(),
            }],
            tail: Link::Ends(vec![Value(2), Value(3)].into()),
        })],
    };
    let main = Proc {
        name: "main".into(),
        borrowed: vec![],
        blocks: vec![Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![
                Instr::Flag {
                    op: FlagOp::Park { z: false },
                    dst: Value(2),
                    src: Value(0),
                },
                Instr::Flag {
                    op: FlagOp::Wake { z: false },
                    dst: Value(3),
                    src: Value(2),
                },
                Instr::Call {
                    dir: Dir::Forward,
                    proc: 0,
                    args: vec![Value(3), Value(1)].into(),
                    results: vec![Value(4), Value(5)].into(),
                },
            ],
            tail: Link::Ends(vec![Value(4), Value(5)].into()),
        })],
    };
    let prog = mk_module(&["x", "y"], vec![leaf, rec, caller_of_rec], main);
    let mut ps = Session::new();
    let warm = ps.prepare(&prog, &prog, "--opt").expect("warm park");
    ps.commit(warm);

    let mut leaf_same_sum = prog.clone();
    Arc::make_mut(&mut leaf_same_sum.procs[0].blocks[0]).body[0] = Instr::Update {
        op: UpdateOp::Xor,
        dst: Value(2),
        src: Value(0),
        e: Expr::Val(Value(1)),
    };
    let step_leaf = ps
        .prepare(&prog, &leaf_same_sum, "--opt")
        .expect("non-recursive unchanged summary");
    assert_eq!(step_leaf.stats().park_path, ParkPath::Incremental);
    assert_certs_identical(
        "non-rec same sum",
        step_leaf.certs(),
        &full_rewrite(&prog, &leaf_same_sum, "--opt").expect("full"),
    );

    let mut leaf_diff_sum = prog.clone();
    leaf_diff_sum.procs[0].borrowed.clear();
    let base_unborrowed = leaf_diff_sum.clone();
    let mut ps_sum = Session::new();
    let warm_sum = ps_sum
        .prepare(&base_unborrowed, &base_unborrowed, "--opt")
        .expect("warm unborrowed");
    ps_sum.commit(warm_sum);

    let mut drop_read = base_unborrowed.clone();
    Arc::make_mut(&mut drop_read.procs[0].blocks[0]).body[0] = Instr::Update {
        op: UpdateOp::Add,
        dst: Value(2),
        src: Value(0),
        e: Expr::Lit(1),
    };
    let step_sum_change = ps_sum
        .prepare(&base_unborrowed, &drop_read, "--opt")
        .expect("summary change falls back");
    assert_eq!(step_sum_change.stats().park_path, ParkPath::Full);
    assert_certs_identical(
        "summary change",
        step_sum_change.certs(),
        &full_rewrite(&base_unborrowed, &drop_read, "--opt").expect("full"),
    );

    let mut caller_parked_base = drop_read.clone();
    caller_parked_base.main.blocks[0] = Arc::new(Block {
        head: Link::Ends(vec![Value(0), Value(1)].into()),
        body: vec![
            Instr::Flag {
                op: FlagOp::Park { z: false },
                dst: Value(2),
                src: Value(1),
            },
            Instr::Call {
                dir: Dir::Forward,
                proc: 0,
                args: vec![Value(0), Value(2)].into(),
                results: vec![Value(3), Value(4)].into(),
            },
            Instr::Flag {
                op: FlagOp::Wake { z: false },
                dst: Value(5),
                src: Value(4),
            },
        ],
        tail: Link::Ends(vec![Value(3), Value(5)].into()),
    });
    let mut caller_parked_break = caller_parked_base.clone();
    Arc::make_mut(&mut caller_parked_break.procs[0].blocks[0]).body[0] = Instr::Update {
        op: UpdateOp::Xor,
        dst: Value(2),
        src: Value(0),
        e: Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(1))),
            Box::new(Expr::Val(Value(1))),
        ),
    };
    let mut ps_caller = Session::new();
    let warm_caller = ps_caller
        .prepare(&caller_parked_base, &caller_parked_base, "--opt")
        .expect("caller parked base passes");
    ps_caller.commit(warm_caller);
    let full_caller_err = full_rewrite(&caller_parked_base, &caller_parked_break, "--opt")
        .expect_err("summary change breaks parked caller");
    let inc_caller_err = match ps_caller.prepare(&caller_parked_base, &caller_parked_break, "--opt")
    {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected caller CallFlags fault, got {}", other.is_ok()),
    };
    assert_eq!(inc_caller_err, full_caller_err);
    assert!(inc_caller_err.contains("call-flags"), "{inc_caller_err}");

    let mut leaf_borrow_bad = prog.clone();
    {
        let b = Arc::make_mut(&mut leaf_borrow_bad.procs[0].blocks[0]);
        b.body[0] = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(2),
            src: Value(1),
            e: Expr::Val(Value(0)),
        };
        b.tail = Link::Ends(vec![Value(0), Value(2)].into());
    }
    let full_borrow_err = full_rewrite(&prog, &leaf_borrow_bad, "--opt").expect_err("borrow fault");
    let inc_borrow_err = match ps.prepare(&prog, &leaf_borrow_bad, "--opt") {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected borrow fault, got {}", other.is_ok()),
    };
    assert_eq!(inc_borrow_err, full_borrow_err);

    for rec_idx in [1usize, 2usize] {
        let mut rec_edit = prog.clone();
        let b = Arc::make_mut(&mut rec_edit.procs[rec_idx].blocks[0]);
        b.body.push(Instr::Update {
            op: UpdateOp::Add,
            dst: Value(4),
            src: Value(2),
            e: Expr::Lit(1),
        });
        b.tail = Link::Ends(vec![Value(4), Value(3)].into());
        let step_rec = ps
            .prepare(&prog, &rec_edit, "--opt")
            .expect("recursive fallback");
        assert_eq!(step_rec.stats().park_path, ParkPath::Full);
        assert_certs_identical(
            &format!("rec proc {rec_idx}"),
            step_rec.certs(),
            &full_rewrite(&prog, &rec_edit, "--opt").expect("full"),
        );
    }

    let mem_base = mk_module(
        &["x", "t"],
        vec![Proc {
            name: "p".into(),
            borrowed: vec![0],
            blocks: vec![
                Arc::new(Block {
                    head: Link::Ends(vec![Value(0), Value(1)].into()),
                    body: vec![Instr::Mem {
                        op: MemOp::Xor,
                        dst: Value(2),
                        src: Value(1),
                        addr: Expr::Val(Value(0)),
                    }],
                    tail: Link::Jump(recant_mir::ir::Label(0), vec![Value(0), Value(2)].into()),
                }),
                Arc::new(Block {
                    head: Link::Jump(recant_mir::ir::Label(0), vec![Value(3), Value(4)].into()),
                    body: vec![Instr::Update {
                        op: UpdateOp::Add,
                        dst: Value(5),
                        src: Value(4),
                        e: Expr::Lit(1),
                    }],
                    tail: Link::Ends(vec![Value(3), Value(5)].into()),
                }),
            ],
        }],
        Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![],
                tail: Link::Ends(vec![Value(0), Value(1)].into()),
            })],
        },
    );
    let mut dirty_sess = Session::new();
    let mut mem_step1 = mem_base.clone();
    Arc::make_mut(&mut mem_step1.procs[0].blocks[0]).body[0] = Instr::Mem {
        op: MemOp::Xor,
        dst: Value(2),
        src: Value(1),
        addr: Expr::Bin(
            BinOp::Xor,
            Box::new(Expr::Val(Value(0))),
            Box::new(Expr::Lit(0)),
        ),
    };
    let s = dirty_sess
        .prepare(&mem_base, &mem_step1, "--opt")
        .expect("init mem park cache");
    dirty_sess.commit(s);

    let mut non_mem_bad_borrow = mem_step1.clone();
    {
        let b = Arc::make_mut(&mut non_mem_bad_borrow.procs[0].blocks[1]);
        b.body[0] = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(5),
            src: Value(3),
            e: Expr::Lit(1),
        };
        b.tail = Link::Ends(vec![Value(5), Value(4)].into());
    }
    let s = dirty_sess
        .prepare(&mem_step1, &non_mem_bad_borrow, "--opt")
        .expect("non-mem block skips park check");
    assert_eq!(s.stats().park_path, ParkPath::Skipped);
    dirty_sess.commit(s);

    let mut mem_step3 = non_mem_bad_borrow.clone();
    Arc::make_mut(&mut mem_step3.procs[0].blocks[0]).body[0] = Instr::Mem {
        op: MemOp::Xor,
        dst: Value(2),
        src: Value(1),
        addr: Expr::Val(Value(0)),
    };
    let full_dirty_err =
        full_rewrite(&non_mem_bad_borrow, &mem_step3, "--opt").expect_err("delayed borrow fault");
    let inc_dirty_err = match dirty_sess.prepare(&non_mem_bad_borrow, &mem_step3, "--opt") {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected delayed borrow fault, got {}", other.is_ok()),
    };
    assert_eq!(inc_dirty_err, full_dirty_err);
    assert!(inc_dirty_err.contains("first module"), "{inc_dirty_err}");
}

#[test]
fn multi_procedure_metadata_and_zero_diff_fallbacks() {
    let base =
        lower_src("a b\nprocedure helper\n  a += 1\nprocedure main\n  call helper;\n  b += 1\n");
    let mut session = Session::new();
    let init = session.prepare(&base, &base, "--opt").expect("same");
    assert_eq!(init.certs().len(), 0);
    assert_eq!(init.stats().wf_path, wf::Path::Local(0));
    session.commit(init);

    let mut both = base.clone();
    assert!(bump_first_lit_in_proc(&mut both.procs[0]));
    assert!(bump_first_lit_in_proc(&mut both.main));
    let multi = session
        .prepare(&base, &both, "--opt")
        .expect("multi-proc fallback");
    assert!(multi.stats().base_hit);
    assert_eq!(multi.stats().wf_path, wf::Path::Whole(wf::Whole::Others));
    assert_certs_identical(
        "multi-proc",
        multi.certs(),
        &full_rewrite(&base, &both, "--opt").expect("full"),
    );

    let mut renamed = base.clone();
    renamed.procs[0].name = "other".into();
    let full_rename_err = full_rewrite(&base, &renamed, "--opt").expect_err("renamed");
    let inc_rename_err = match session.prepare(&base, &renamed, "--opt") {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected rename error, got {}", other.is_ok()),
    };
    assert_eq!(inc_rename_err, full_rename_err);

    let mut changed_call = base.clone();
    for ins in &mut Arc::make_mut(&mut changed_call.main.blocks[0]).body {
        if let Instr::Call { dir, .. } = ins {
            *dir = Dir::Backward;
        }
    }
    let full_call_err = full_rewrite(&base, &changed_call, "--opt").expect_err("call dir");
    let inc_call_err = match session.prepare(&base, &changed_call, "--opt") {
        Err(StepError::Encode(e)) => e.to_string(),
        other => panic!("expected call dir error, got {}", other.is_ok()),
    };
    assert_eq!(inc_call_err, full_call_err);

    let deep_clone = Module {
        vars: base.vars.clone(),
        procs: base
            .procs
            .iter()
            .map(|p| Proc {
                borrowed: p.borrowed.clone(),
                name: p.name.clone(),
                blocks: p.blocks.iter().map(|b| Arc::new((**b).clone())).collect(),
            })
            .collect(),
        main: Proc {
            borrowed: base.main.borrowed.clone(),
            name: base.main.name.clone(),
            blocks: base
                .main
                .blocks
                .iter()
                .map(|b| Arc::new((**b).clone()))
                .collect(),
        },
    };
    let cloned_step = session
        .prepare(&base, &deep_clone, "--opt")
        .expect("deep clone same");
    assert_eq!(cloned_step.certs().len(), 0);
    session.commit(cloned_step);
    let after_clone = session
        .prepare(&deep_clone, &deep_clone, "--opt")
        .expect("anchored to deep clone");
    assert!(after_clone.stats().base_hit);
}

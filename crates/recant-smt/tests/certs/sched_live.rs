use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Link, Module, UpdateOp, Value};
use recant_mir::wf;
use recant_opt::sched::schedule;
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::model::Val;
use recant_smt::rmir::EncodeError;
use recant_smt::sched_cert;
use recant_smt::solver::ATTEMPT_RLIMIT;
use std::sync::Arc;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const DUAL_CHACHA_QR: &str = include_str!("../../../recant-opt/tests/fixtures/dual_chacha_qr.rc");
const MULTI_CALL_ARX: &str = include_str!("../../../recant-opt/tests/fixtures/multi_call_arx.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const SIPHASH: &str = include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc");
const FIR_ARRAY: &str = include_str!("../../../../spec/lang/examples/scoped/fir_array.rc");
const CRC32_BYTE: &str = include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc");
const PID_STRUCT: &str = include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc");

const ASSERT_THEN_BURN: &str =
    "x y\nprocedure main\n  if 1 then skip else skip fi x == 0;\n  burn y\n";
const BURN_THEN_ASSERT: &str =
    "x y\nprocedure main\n  burn y;\n  if 1 then skip else skip fi x == 0\n";
const LOOP_PARK_SAFE: &str = "\
a b s i
procedure main
  park s;
  from i == 0 do
    a += b;
    b ^= 1
  loop i += 1 until i == 2;
  wake s
";
const LOOP_PARK_READ_MUTANT: &str = "\
a b s i
procedure main
  park s;
  from i == 0 do
    a += s ^ s;
    a += b;
    b ^= 1
  loop i += 1 until i == 2;
  wake s
";
const LOOP_WAKE_CALL_A: &str = "\
a b c s i
procedure waker
  wake s
procedure main
  park s;
  from i == 0 do
    call waker;
    c += 1;
    a += b;
    park s
  loop i += 1 until i == 2;
  wake s
";
const LOOP_WAKE_CALL_OK: &str = "\
a b c s i
procedure waker
  wake s
procedure main
  park s;
  from i == 0 do
    c += 1;
    call waker;
    a += b;
    park s
  loop i += 1 until i == 2;
  wake s
";
const LOOP_WAKE_CALL_BAD: &str = "\
a b c s i
procedure waker
  wake s
procedure main
  park s;
  from i == 0 do
    call waker;
    c += 1;
    a -= b;
    park s
  loop i += 1 until i == 2;
  wake s
";

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

fn rewrite_val(e: &mut Expr, from: Value, to: Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => {
            if *v == from {
                *v = to;
            }
        }
        Expr::Bin(_, a, b) => {
            rewrite_val(a, from, to);
            rewrite_val(b, from, to);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rewrite_val(a, from, to),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| rewrite_val(a, from, to)),
    }
}

fn break_raw_dependence(orig: &Module, proc_idx: Option<usize>, idx: usize) -> Module {
    let mut bad = orig.clone();
    let proc = match proc_idx {
        Some(i) => &mut bad.procs[i],
        None => &mut bad.main,
    };
    let blk = Arc::make_mut(&mut proc.blocks[0]);
    let (src0, dst0) = match &blk.body[idx] {
        Instr::Update { src, dst, .. } => (*src, *dst),
        other => panic!("expected Update at {idx}, got {other:?}"),
    };
    if let Instr::Update { e, .. } = &mut blk.body[idx + 1] {
        assert!(e.reads(dst0));
        rewrite_val(e, dst0, src0);
    } else {
        panic!("expected Update at {}", idx + 1);
    }
    blk.body.swap(idx, idx + 1);
    bad
}

fn read_x_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("x{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("x_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

fn flip_first_chain_tail_cond(orig: &Module) -> Module {
    let mut bad = orig.clone();
    let chains = recant_opt::sched::guards::chains(&bad.main);
    let last_bi = chains
        .iter()
        .find_map(|c| {
            let bi = *c.members.last()?;
            matches!(bad.main.blocks[bi].tail, Link::Fork(_)).then_some(bi)
        })
        .expect("chain with Fork tail");
    let blk = Arc::make_mut(&mut bad.main.blocks[last_bi]);
    if let Link::Fork(f) = &mut blk.tail {
        let old = f.cond.clone();
        f.cond = Expr::Not(Box::new(old));
    }
    bad
}

#[test]
fn sched_cert_builds_whole_module_forward_equiv_and_unit_certs() {
    for (name, src) in [
        ("dual_chacha_qr", DUAL_CHACHA_QR),
        ("multi_call_arx", MULTI_CALL_ARX),
        ("expressions", EXPRESSIONS),
    ] {
        let orig = lower_src(src);
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name}");
        let (ca, cb) = (
            wf::check(&orig).expect("wf"),
            wf::check(&sched_mod).expect("wf"),
        );
        let cert = sched_cert::forward_equiv(&ca, &cb, &[], name).expect("forward_equiv");
        assert_eq!(cert.claim, Claim::Sched, "{name}");
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"), "{name}");
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2, "{name}");
    }

    for (name, src) in [
        ("siphash_round", SIPHASH),
        ("fir_array", FIR_ARRAY),
        ("crc32_byte", CRC32_BYTE),
        ("pid_struct", PID_STRUCT),
    ] {
        let orig = lower_src(src);
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name}");
        let (ca, cb) = (
            wf::check(&orig).expect("wf"),
            wf::check(&sched_mod).expect("wf"),
        );
        let certs = sched_cert::certify_module(&ca, &cb, &[], name).expect("certify_module");
        assert!(!certs.is_empty(), "{name}");
        assert!(certs.iter().all(|c| c.claim == Claim::Sched), "{name}");
    }

    let wake_a = lower_src(LOOP_WAKE_CALL_A);
    let wake_ca = wf::check(&wake_a).expect("wf");
    let mut bad_borrowed = wake_a.clone();
    bad_borrowed.procs[0].borrowed.push(0);
    let bb_cb = wf::check(&bad_borrowed).expect("wf");
    assert!(matches!(
        sched_cert::changed_unit_certs(&wake_ca, &bb_cb, "bad-borrowed"),
        Err(EncodeError::Malformed { .. })
    ));

    let fir = lower_src(FIR_ARRAY);
    let fir_ca = wf::check(&fir).expect("wf");

    let mut bad_head = fir.clone();
    let fir_chains = recant_opt::sched::guards::chains(&bad_head.main);
    let inner_members: std::collections::HashSet<usize> = fir_chains
        .iter()
        .flat_map(|c| c.members.iter().skip(1).copied())
        .collect();
    let outer_fork = bad_head
        .main
        .blocks
        .iter()
        .enumerate()
        .find_map(|(i, b)| {
            (!inner_members.contains(&i) && matches!(b.head, Link::Fork(_))).then_some(i)
        })
        .expect("outer fork head");
    if let Link::Fork(f) = &mut Arc::make_mut(&mut bad_head.main.blocks[outer_fork]).head {
        f.cond = Expr::Lit(1);
    }
    let bh_cb = wf::check(&bad_head).expect("wf");
    assert!(matches!(
        sched_cert::changed_unit_certs(&fir_ca, &bh_cb, "bad-head"),
        Err(EncodeError::Malformed { .. })
    ));

    let park_safe = lower_src(LOOP_PARK_SAFE);
    let park_bad = lower_src(LOOP_PARK_READ_MUTANT);
    let (ps_ca, pb_cb) = (
        wf::check(&park_safe).expect("wf"),
        wf::check(&park_bad).expect("wf"),
    );
    assert!(
        matches!(
            sched_cert::certify_module(&ps_ca, &pb_cb, &[], "park-read-mutant"),
            Err(EncodeError::Malformed { .. })
        ),
        "reading parked slot outside changed block must fail park::check"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn sched_cert_proves_live_forward_equiv_and_refutes_corrupted_schedules_in_z3() {
    let solver = z3();

    for (name, src) in [
        ("dual_chacha_qr", DUAL_CHACHA_QR),
        ("multi_call_arx", MULTI_CALL_ARX),
        ("expressions", EXPRESSIONS),
        ("siphash_round", SIPHASH),
        ("fir_array", FIR_ARRAY),
        ("crc32_byte", CRC32_BYTE),
        ("pid_struct", PID_STRUCT),
    ] {
        let orig = lower_src(src);
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name}");
        sched_cert::prove(&solver, &orig, &sched_mod, &[], name, ATTEMPT_RLIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    let chacha = lower_src(CHACHA_QR);
    let chacha_bad = break_raw_dependence(&chacha, None, 0);
    let (ca, cb) = (
        wf::check(&chacha).expect("wf"),
        wf::check(&chacha_bad).expect("wf"),
    );
    let cert1 =
        sched_cert::forward_equiv(&ca, &cb, &[], "chacha-sched-raw-mutant").expect("cert builds");
    let v1 = cert::prove(&solver, &cert1).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!(
            "expected Refuted for ChaCha schedule RAW break, got {:?}",
            v1.outcome
        );
    };
    let st1 = read_x_words(&cex1, chacha.vars.len());
    assert_ne!(
        run(&ca, Dir::Forward, 4, 0, &st1),
        run(&cb, Dir::Forward, 4, 0, &st1)
    );
    assert!(
        sched_cert::prove(
            &solver,
            &chacha,
            &chacha_bad,
            &[],
            "chacha-bad",
            ATTEMPT_RLIMIT
        )
        .is_err()
    );

    let lin = lower_src(LINEAR_LAYER);
    let lin_bad = break_raw_dependence(&lin, Some(0), 1);
    let (la, lb) = (
        wf::check(&lin).expect("wf"),
        wf::check(&lin_bad).expect("wf"),
    );
    let cert2 =
        sched_cert::forward_equiv(&la, &lb, &[], "linear-sched-raw-mutant").expect("cert builds");
    let v2 = cert::prove(&solver, &cert2).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for linear_layer RAW break, got {:?}",
            v2.outcome
        );
    };
    let st2 = read_x_words(&cex2, lin.vars.len());
    assert_ne!(
        run(&la, Dir::Forward, 4, 0, &st2),
        run(&lb, Dir::Forward, 4, 0, &st2)
    );
    assert!(sched_cert::prove(&solver, &lin, &lin_bad, &[], "lin-bad", ATTEMPT_RLIMIT).is_err());

    let fir = lower_src(FIR_ARRAY);
    let fir_bad_tail = flip_first_chain_tail_cond(&fir);
    assert_ne!(fir, fir_bad_tail);
    assert!(
        sched_cert::prove(
            &solver,
            &fir,
            &fir_bad_tail,
            &[],
            "fir-tail-flip",
            ATTEMPT_RLIMIT
        )
        .is_err(),
        "flipped Link::Fork tail branch condition on looped chain must be refuted"
    );

    let mut fir_del_assert = fir.clone();
    let inner_join = recant_opt::sched::guards::chains(&fir_del_assert.main)
        .iter()
        .find_map(|c| c.members.get(1).copied())
        .expect("internal assertion join");
    if let Link::Fork(f) = &mut Arc::make_mut(&mut fir_del_assert.main.blocks[inner_join]).head {
        f.cond = Expr::Lit(1);
    }
    assert!(
        sched_cert::prove(
            &solver,
            &fir,
            &fir_del_assert,
            &[],
            "fir-del-internal-assert",
            ATTEMPT_RLIMIT
        )
        .is_err(),
        "deleted internal assertion diamond in chain must be refuted by Z3"
    );

    let sip = lower_src(SIPHASH);
    let mut sip_bad = sip.clone();
    let target_bi = sip_bad
        .main
        .blocks
        .iter()
        .position(|b| {
            b.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::Update {
                        op: UpdateOp::Add,
                        ..
                    }
                )
            })
        })
        .expect("add update in siphash");
    let blk = Arc::make_mut(&mut sip_bad.main.blocks[target_bi]);
    for ins in &mut blk.body {
        if let Instr::Update { op, .. } = ins
            && *op == UpdateOp::Add
        {
            *op = UpdateOp::Xor;
            break;
        }
    }
    assert!(
        sched_cert::prove(
            &solver,
            &sip,
            &sip_bad,
            &[],
            "siphash-unit-mutant",
            ATTEMPT_RLIMIT
        )
        .is_err(),
        "corrupted update inside looped changed_unit_certs module must be refuted"
    );

    let wake_a = lower_src(LOOP_WAKE_CALL_A);
    let wake_ok = lower_src(LOOP_WAKE_CALL_OK);
    let wake_bad = lower_src(LOOP_WAKE_CALL_BAD);
    sched_cert::prove(
        &solver,
        &wake_a,
        &wake_ok,
        &[],
        "wake-callee-ok",
        ATTEMPT_RLIMIT,
    )
    .expect("valid hoist across waking callee must prove");
    assert!(
        sched_cert::prove(
            &solver,
            &wake_a,
            &wake_bad,
            &[],
            "wake-callee-bad",
            ATTEMPT_RLIMIT
        )
        .is_err(),
        "corruption after callee that wakes parked slot must be refuted, not vacuously proved"
    );

    let ab_before = lower_src(ASSERT_THEN_BURN);
    let ab_after = lower_src(BURN_THEN_ASSERT);
    let (ab_ca, ab_cb) = (
        wf::check(&ab_before).expect("wf"),
        wf::check(&ab_after).expect("wf"),
    );
    let ab_fwd = sched_cert::forward_equiv(&ab_ca, &ab_cb, &[], "bwd-burn-fwd-only").expect("fwd");
    assert_eq!(
        cert::prove(&solver, &ab_fwd).expect("decided").outcome,
        Outcome::Proved,
        "forward_equiv alone cannot distinguish burn/assert order"
    );
    assert!(
        sched_cert::prove(
            &solver,
            &ab_before,
            &ab_after,
            &[],
            "bwd-burn-assert",
            ATTEMPT_RLIMIT
        )
        .is_err(),
        "forward-equiv but backward-divergent burn/assert reorder must be refuted"
    );
}

//! Z3 `QF_BV` formal verification suite for Edition 2028 Law L13 bounded SPSC
//! FIFO reversibility, Kahn confluence, spatial isolation, commit horizon
//! non-reversibility, and negative mutant refutations.

use crate::support::z3;
use recant_smt::cert::{Certificate, Cex, Claim, Outcome};
use recant_smt::model::Val;
use recant_smt::smtlib::{Script, Sort, eq, lit, not};
use recant_smt::solver::Z3;
use recant_smt::spatial_l13_cert::{self as l13, FifoConfig, mutants};

const CAPACITIES: [usize; 3] = [1, 2, 3];

const MAX_EXPECTED_RLIMIT: u64 = l13::SPATIAL_RLIMIT;

#[derive(Clone, Debug, PartialEq, Eq)]
struct SimFifo {
    buf: Vec<u32>,
    head: usize,
    tail: usize,
    count: usize,
}

impl SimFifo {
    fn capacity(&self) -> usize {
        self.buf.len()
    }

    fn is_wf(&self) -> bool {
        let cap = self.capacity();
        if cap == 0 || self.head >= cap || self.tail >= cap || self.count > cap {
            return false;
        }
        if (self.head + self.count) % cap != self.tail {
            return false;
        }
        for i in 0..cap {
            let dist = (i + cap - self.head) % cap;
            if dist >= self.count && self.buf[i] != 0 {
                return false;
            }
        }
        true
    }

    fn commit(&self) -> Self {
        let cap = self.capacity();
        assert!(self.count > 0);
        let mut next = self.clone();
        next.buf[self.head] = 0;
        next.head = (self.head + 1) % cap;
        next.count -= 1;
        next
    }
}

fn cex_word(cex: &Cex, name: &str) -> u32 {
    let (_, val) = cex
        .iter()
        .find(|(k, _)| k == name)
        .unwrap_or_else(|| panic!("missing counterexample variable {name} in {cex:?}"));
    match val {
        Val::Bv(v) => *v as u32,
        other => panic!("expected bitvector for {name}, got {other:?}"),
    }
}

fn read_fifo(cex: &Cex, prefix: &str, cap: usize) -> SimFifo {
    let buf = (0..cap)
        .map(|i| cex_word(cex, &format!("{prefix}_b{i}")))
        .collect();
    SimFifo {
        buf,
        head: cex_word(cex, &format!("{prefix}_head")) as usize,
        tail: cex_word(cex, &format!("{prefix}_tail")) as usize,
        count: cex_word(cex, &format!("{prefix}_count")) as usize,
    }
}

fn assert_qf_bv_shape(cert: &Certificate) {
    assert_eq!(cert.claim, Claim::SpatialL13, "{}", cert.name);
    assert!(
        cert.query.starts_with("(set-logic QF_BV)\n"),
        "{} must be pure QF_BV",
        cert.name
    );
    assert_eq!(
        cert.query.matches("(check-sat)\n").count(),
        2,
        "{} must run non-vacuity check plus negated claim check",
        cert.name
    );
}

fn prove_theorem(z3: &Z3, cert: &Certificate) {
    assert_qf_bv_shape(cert);
    let v = l13::decide(z3, cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
    assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
    assert!(
        v.rlimit <= MAX_EXPECTED_RLIMIT,
        "{} exceeded low rlimit bound: {}",
        cert.name,
        v.rlimit
    );
    println!(
        "L13_RESULT\tPROVED\t{}\trlimit={}\tsecs={:.4}",
        cert.name, v.rlimit, v.secs
    );
}

fn refute_mutant(z3: &Z3, cert: &Certificate) -> Cex {
    assert_qf_bv_shape(cert);
    let v = l13::decide(z3, cert).unwrap_or_else(|e| panic!("{}: {e}", cert.name));
    assert!(
        v.rlimit <= MAX_EXPECTED_RLIMIT,
        "{} exceeded low rlimit bound: {}",
        cert.name,
        v.rlimit
    );
    let Outcome::Refuted(cex) = v.outcome else {
        panic!("expected Refuted for {}, got {:?}", cert.name, v.outcome);
    };
    assert!(
        !cex.is_empty(),
        "{} returned empty counterexample",
        cert.name
    );
    println!(
        "L13_RESULT\tREFUTED\t{}\trlimit={}\tsecs={:.4}",
        cert.name, v.rlimit, v.secs
    );
    cex
}

#[test]
#[ignore = "needs Z3: Law L13 spatial FIFO certificates"]
fn law_l13_theorems_prove_across_power_and_non_power_capacities() {
    let z3 = z3();
    for cap in CAPACITIES {
        let cfg = FifoConfig::new(cap);
        let suite = l13::suite_for_capacity(cfg).expect("valid capacity");
        let expected_len = if cap == 1 { 5 } else { 6 };
        assert_eq!(suite.len(), expected_len, "capacity {cap}");
        for cert in &suite {
            prove_theorem(&z3, cert);
        }
    }
    let narrow = FifoConfig::with_word_bits(3, 16);
    let narrow_suite = l13::suite_for_capacity(narrow).expect("16-bit capacity 3");
    for cert in &narrow_suite {
        prove_theorem(&z3, cert);
    }
    for _ in 0..2 {
        let low = l13::decide_with_rlimit(&z3, &narrow_suite[0], 1).expect("low rlimit decides");
        assert!(
            matches!(low.outcome, Outcome::Unknown(_)),
            "warm cache must not bypass low rlimit cap: {:?}",
            low.outcome
        );
    }
}

#[test]
#[ignore = "needs Z3: Law L13 spatial FIFO certificates"]
fn law_l13_commit_injectivity_refutes_with_concrete_collision_witness() {
    let z3 = z3();
    for cap in CAPACITIES {
        let cert = mutants::commit_injectivity_claim(FifoConfig::new(cap)).expect("builds");
        let cex = refute_mutant(&z3, &cert);
        let q1 = read_fifo(&cex, "q1", cap);
        let q2 = read_fifo(&cex, "q2", cap);
        assert!(q1.is_wf() && q1.count > 0, "cap={cap} q1={q1:?}");
        assert!(q2.is_wf() && q2.count > 0, "cap={cap} q2={q2:?}");
        assert_ne!(q1, q2, "cap={cap} witness states must differ");
        assert_eq!(
            q1.commit(),
            q2.commit(),
            "cap={cap} witness states must map to identical post-commit state"
        );
    }
}

#[test]
#[ignore = "needs Z3: Law L13 spatial FIFO certificates"]
fn law_l13_negative_mutants_refute_with_verified_counterexamples() {
    let z3 = z3();
    for cap in CAPACITIES {
        let cfg = FifoConfig::new(cap);

        let wrap_cex = refute_mutant(&z3, &mutants::off_by_one_wraparound(cfg).expect("wrap"));
        let wrap_q = read_fifo(&wrap_cex, "q", cap);
        assert!(wrap_q.is_wf(), "cap={cap} wrap_q={wrap_q:?}");
        assert!(wrap_q.count < cap, "cap={cap} wrap_q={wrap_q:?}");
        assert_eq!(wrap_q.tail, cap - 1, "cap={cap} must hit wrap boundary");

        let full_cex = refute_mutant(&z3, &mutants::lossy_full_fifo_overwrite(cfg).expect("full"));
        let full_q = read_fifo(&full_cex, "q", cap);
        assert!(full_q.is_wf(), "cap={cap} full_q={full_q:?}");
        assert_eq!(full_q.count, cap, "cap={cap} must hit full FIFO overwrite");

        let dirty_recv_cex = refute_mutant(
            &z3,
            &mutants::dirty_slot_leak_recv(cfg).expect("dirty recv"),
        );
        let dirty_recv_q = read_fifo(&dirty_recv_cex, "q", cap);
        assert!(
            dirty_recv_q.is_wf(),
            "cap={cap} dirty_recv_q={dirty_recv_q:?}"
        );
        assert!(dirty_recv_q.count > 0, "cap={cap}");
        assert_ne!(
            dirty_recv_q.buf[dirty_recv_q.head], 0,
            "cap={cap} popped head slot must be non-zero to expose dirty slot leak"
        );

        let dirty_send_cex = refute_mutant(
            &z3,
            &mutants::dirty_slot_leak_send(cfg).expect("dirty send"),
        );
        let dirty_send_q = read_fifo(&dirty_send_cex, "q", cap);
        let x_in = cex_word(&dirty_send_cex, "x_in");
        assert!(
            dirty_send_q.is_wf() && dirty_send_q.count < cap,
            "cap={cap}"
        );
        assert_ne!(x_in, 0, "cap={cap} non-zero sender word exposes leak");

        if cap >= 2 {
            let ptr_cex = refute_mutant(
                &z3,
                &mutants::corrupted_unsend_pointer(cfg).expect("corrupt unsend"),
            );
            let ptr_q = read_fifo(&ptr_cex, "q", cap);
            assert!(ptr_q.is_wf() && ptr_q.count < cap, "cap={cap}");

            let kahn_cex = refute_mutant(
                &z3,
                &mutants::kahn_missing_nonfull_guard(cfg).expect("kahn mutant"),
            );
            let kahn_q = read_fifo(&kahn_cex, "q", cap);
            assert!(kahn_q.is_wf() && kahn_q.count == cap, "cap={cap}");
        }

        let alias_cex = refute_mutant(&z3, &mutants::nonlinear_alias_leak(cfg).expect("alias"));
        let a0 = cex_word(&alias_cex, "r_a0");
        let a1 = cex_word(&alias_cex, "r_a1");
        assert_ne!(
            a0.wrapping_add(a1),
            0,
            "cap={cap} non-zero Region A output must corrupt Region B word"
        );

        let all_mutants = mutants::suite_for_capacity(cfg).expect("mutants list");
        let expected_mutants = if cap == 1 { 6 } else { 8 };
        assert_eq!(all_mutants.len(), expected_mutants, "cap={cap}");
    }
}

#[test]
#[ignore = "needs Z3: Law L13 vacuous premise check"]
fn law_l13_non_vacuity_fails_closed() {
    let z3 = z3();
    let mut cert = l13::send_unsend_involution(FifoConfig::new(2)).expect("builds");
    let bogus = "(assert (= q_count (_ bv99 32)))\n(check-sat)\n";
    cert.query = cert.query.replacen("(check-sat)\n", bogus, 1);
    let v = l13::decide(&z3, &cert).expect("z3 decides");
    assert_eq!(v.outcome, Outcome::Vacuous);
}

#[test]
#[ignore = "needs Z3: Law L13 vacuous premise check"]
fn make_cert_detects_vacuous_contradictory_premises_in_live_z3() {
    let z3 = z3();
    let mut s = Script::new();
    let x = s.declare("x", Sort::Bv(32));
    s.assert_named("x_zero", &eq(&x, &lit(32, 0)));
    s.assert_named("x_one", &eq(&x, &lit(32, 1)));
    let premises = s.clone();
    s.assert_named("trivial_neg", &not(&eq(&x, &x)));
    let cert = Certificate {
        claim: Claim::SpatialL13,
        name: "vacuous_probe".into(),
        query: format!(
            "{}(check-sat)\n(reset)\n{}(check-sat)\n",
            premises.text(),
            s.text()
        ),
        inputs: vec![x],
        lemmas: Vec::new(),
        refine: None,
    };
    let verdict = l13::decide(&z3, &cert).expect("z3 decides");
    assert_eq!(verdict.outcome, Outcome::Vacuous);
}

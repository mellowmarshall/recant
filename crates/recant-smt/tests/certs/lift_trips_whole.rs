//! Whole-run pass-sum (`Whole`) and 0-pass (`never_entered`) certificate
//! checks for `recant_smt::lift_trips` (#470): Z3 proofs and near-miss
//! refutations (`whole_proves`), plus Tier 1 structural checks pinning every
//! step's `step_lemma_func`, every assumed step and bound in `whole_func`,
//! the non-vacuous `beyond` guard of `0`-pass `certificate`, and `validate`
//! refusals (`PASS_HI`, missing loops, mismatched unrolls).

#[cfg(feature = "opt-in")]
use super::lift_trips::passes;
use crate::support::{demangled, suite};
#[cfg(feature = "opt-in")]
use recant_lift::Lifted;
use recant_lift::trips::Step;
#[cfg(feature = "opt-in")]
use recant_smt::cert::{self, Outcome};
use recant_smt::lift_trips::{
    certificate, near_miss, stated, step_lemma, step_lemma_func, whole_certificate, whole_func,
};
#[cfg(feature = "opt-in")]
use recant_smt::llvm_ir::Func;
use recant_smt::llvm_ir::{self, Arg, Ins, Kind, Term};

/// With Z3: when `l` states a whole-run pass cap (#470), each step fact
/// proves and its bound one tighter is refuted, and the whole-run cap
/// proves and one pass smaller is refuted (and exceeded by a real run).
#[cfg(feature = "opt-in")]
pub(super) fn whole_proves(z3: &recant_smt::solver::Z3, f: &Func, l: &Lifted, name: &str) {
    let Some(w) = &l.whole else {
        assert_ne!(name, "suite::arith::gcd");
        return;
    };
    assert_eq!((name, w.n), ("suite::arith::gcd", 95));
    let mut step_max = 0u64;
    let mut tight_max = 0u64;
    for k in 0..w.steps.len() {
        let c = step_lemma(f, l, w, k, name).expect("step lemma");
        let v = cert::prove(z3, &c).expect("ran");
        step_max = step_max.max(v.rlimit);
        assert_eq!(
            v.outcome,
            Outcome::Proved,
            "{name} step {k}: {:?}",
            w.steps[k]
        );

        let mut tighter = w.clone();
        tighter.steps[k].c -= 1;
        let c = step_lemma(f, l, &tighter, k, name).expect("tighter step");
        let v = cert::prove(z3, &c).expect("ran");
        tight_max = tight_max.max(v.rlimit);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name} step {k} tighter: {:?}",
            v.outcome
        );
    }
    eprintln!(
        "{name} {} whole steps proved (max rlimit {step_max}), tighter refuted (max rlimit {tight_max})",
        w.steps.len()
    );
    let c = whole_certificate(f, l, w, name).expect("whole cert");
    let v = cert::prove(z3, &c).expect("ran");
    eprintln!(
        "{name} whole <= {}: {:?}, rlimit {}",
        w.n, v.outcome, v.rlimit
    );
    assert_eq!(v.outcome, Outcome::Proved, "{name} whole <= {}", w.n);

    let mut less = w.clone();
    less.n -= 1;
    let c = whole_certificate(f, l, &less, name).expect("whole near miss");
    let v = cert::prove(z3, &c).expect("ran");
    eprintln!("{name} whole <= {} (one less): rlimit {}", less.n, v.rlimit);
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);

    let ran = passes::passes(l, &[u32::MAX, u32::MAX - 1]).expect("the run ends");
    let total: u64 = ran.iter().map(|(_, n)| *n).sum();
    assert_eq!(total, w.n, "real run attains whole-run cap");
}

/// Exact instruction sequence `step_test` emits for `s` with incoming `passes`.
fn expected_step_test(s: &Step, passes: Arg) -> (Vec<Ins>, String) {
    let w = s.width;
    let tag = format!("step.{}", s.at);
    let n = |x: &str| format!("{tag}.{x}");
    let local = |x: &str| Arg::Local(x.to_string());
    let bin = |op: &str, a: Arg, b: Arg| Kind::Bin {
        op: op.into(),
        flags: Vec::new(),
        a,
        b,
    };
    let icmp = |pred: &str, width: u32, a: Arg, b: Arg| Kind::Icmp {
        pred: pred.into(),
        samesign: false,
        w: width,
        a,
        b,
    };
    let ins = |x: &str, width: u32, kind: Kind| Ins {
        name: Some(n(x)),
        width,
        kind,
    };
    let mut insts = Vec::new();
    let mut bit_len = |word: &str, pfx: &str| -> Arg {
        let (mut cur, mut msb, mut sh) = (local(word), Arg::Int(0), w / 2);
        while sh >= 1 {
            let (shr, hi, bit) = (
                format!("{pfx}.shr{sh}"),
                format!("{pfx}.hi{sh}"),
                format!("{pfx}.bit{sh}"),
            );
            let (sh_v, shr_v, hi_v) = (Arg::Int(u64::from(sh)), local(&n(&shr)), local(&n(&hi)));
            insts.push(ins(&shr, w, bin("lshr", cur.clone(), sh_v.clone())));
            insts.push(ins(&hi, 1, icmp("ne", w, shr_v.clone(), Arg::Int(0))));
            insts.push(ins(&bit, w, Kind::Select(hi_v.clone(), sh_v, Arg::Int(0))));
            msb = match msb {
                Arg::Int(0) => local(&n(&bit)),
                prev_msb => {
                    let or = format!("{pfx}.msb{sh}");
                    insts.push(ins(&or, w, bin("or", prev_msb, local(&n(&bit)))));
                    local(&n(&or))
                }
            };
            if sh > 1 {
                let nxt = format!("{pfx}.cur{sh}");
                insts.push(ins(&nxt, w, Kind::Select(hi_v, shr_v, cur)));
                cur = local(&n(&nxt));
            }
            sh /= 2;
        }
        let (z, len) = (format!("{pfx}.msb64"), format!("{pfx}.len64"));
        insts.push(ins(
            &z,
            64,
            Kind::Cast {
                op: "zext".into(),
                flags: Vec::new(),
                from: w,
                a: msb,
            },
        ));
        insts.push(ins(&len, 64, bin("add", local(&n(&z)), Arg::Int(1))));
        local(&n(&len))
    };
    let (la, lb) = (bit_len(&s.a, "a"), bit_len(&s.b, "b"));
    insts.extend([
        ins("a.nz", 1, icmp("ne", w, local(&s.a), Arg::Int(0))),
        ins("b.nz", 1, icmp("ne", w, local(&s.b), Arg::Int(0))),
        ins("nz", 1, bin("and", local(&n("a.nz")), local(&n("b.nz")))),
        ins("ab", 64, bin("add", la, lb)),
        ins("tot", 64, bin("add", passes, local(&n("ab")))),
        ins(
            "le",
            1,
            icmp("ule", 64, local(&n("tot")), Arg::Int(u64::from(s.c))),
        ),
        ins("ok", 1, bin("and", local(&n("nz")), local(&n("le")))),
        ins("holds", 1, Kind::Freeze(local(&n("ok")))),
    ]);
    (insts, n("holds"))
}

fn assert_non_vacuous_beyond(query: &str, ctx: &str) {
    let defs: Vec<&str> = query
        .lines()
        .filter(|l| l.starts_with("(define-fun beyond"))
        .collect();
    assert!(!defs.is_empty(), "{ctx}: missing beyond definition");
    for d in defs {
        let rhs = d
            .split_once("() Bool ")
            .and_then(|(_, r)| r.strip_suffix(')'))
            .unwrap_or_else(|| panic!("{ctx}: malformed beyond line: {d}"));
        assert!(
            rhs != "false" && (rhs.starts_with("lg") || rhs.starts_with("(or lg")),
            "{ctx}: vacuous beyond definition: {d}"
        );
    }
    assert!(
        !query.contains("(assert false)"),
        "{ctx}: tautological assert false"
    );
    assert!(
        query.lines().any(|l| l.starts_with("(assert beyond")),
        "{ctx}: missing beyond goal assertion"
    );
}

/// Light (no Z3): `gcd`'s 0-pass certificate for `bb11~32`, all 34 bit-length
/// step lemmas, and its 95-pass whole-run certificate build, encode non-vacuous
/// queries, pin every step's checked and assumed bounds, and reject tampered
/// loop lists, unroll counts, or counts at/above `PASS_HI` (`2^32`).
#[test]
fn whole_run_and_zero_pass_certificates_encode_and_validate_premises() {
    let sym = llvm_ir::defines(suite::ir())
        .into_iter()
        .find(|s| demangled(s) == "suite::arith::gcd")
        .expect("gcd is defined");
    let l = recant_lift::lift(suite::ir(), &sym).expect("lifts");
    let f = llvm_ir::read(suite::ir(), &sym).expect("read");
    let counts = stated(&l).expect("stated");
    assert_eq!(counts.last(), Some(&("bb11~32".to_string(), 0)));
    assert!(near_miss(&f, &l, &counts, counts.len() - 1, "gcd").is_err());

    let c0 = certificate(&f, &l, &[], &("bb11~32".into(), 0), "gcd").expect("0-pass encodes");
    assert_non_vacuous_beyond(&c0.query, "bb11~32 0-pass");

    let w = l.whole.as_ref().expect("gcd states whole-run cap");
    assert_eq!((w.n, w.blocks.len(), w.steps.len()), (95, 35, 34));

    for k in 0..w.steps.len() {
        let s = &w.steps[k];
        assert_eq!(s.c, 64 + u32::try_from(k).unwrap(), "step {k} bound");
        let g = step_lemma_func(&f, &l, w, k).expect("step func");
        let blk = |lbl: &str| {
            g.blocks
                .iter()
                .find(|b| b.label == lbl)
                .unwrap_or_else(|| panic!("step {k}: no block `%{lbl}`"))
        };
        let (at, head) = (&s.at, format!("step.check.{}", s.at));
        let (ok, fail) = (format!("step.ok.{at}"), format!("step.fail.{at}"));
        let head_blk = blk(&head);
        for j in 0..s.unroll.1 {
            let copy = recant_smt::llvm_unroll::label(&s.unroll.0, j);
            let after = format!("passes.after.{copy}");
            assert!(
                matches!(
                    blk(&copy).insts.first(),
                    Some(Ins { name: Some(nm), width: 64, kind: Kind::Bin { op, b: Arg::Int(1), .. } })
                        if nm == &after && op == "add"
                ),
                "step {k}: copy `{copy}` missing +1 pass tick"
            );
        }
        let tot_name = format!("step.{at}.tot");
        let p_in = head_blk
            .insts
            .iter()
            .find_map(|i| match (&i.name, &i.kind) {
                (Some(nm), Kind::Bin { op, a, .. }) if nm == &tot_name && op == "add" => {
                    Some(a.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("step {k}: missing `{tot_name}`"));
        match head_blk
            .phis
            .iter()
            .find(|p| p.name == format!("passes.in.{at}"))
        {
            Some(phi) => {
                assert_eq!(p_in, Arg::Local(phi.name.clone()), "step {k} p_in phi");
                assert!(
                    phi.incoming
                        .iter()
                        .any(|(a, _)| matches!(a, Arg::Local(x) if x.starts_with("passes."))),
                    "step {k}: `passes.in.{at}` must carry accumulated passes"
                );
            }
            None => assert!(
                matches!(&p_in, Arg::Local(x) if x.starts_with("passes.after.") || x.starts_with("passes.in.")),
                "step {k}: non-counter p_in {p_in:?}"
            ),
        }
        let (want_check, want_holds) = expected_step_test(s, p_in);
        assert_eq!(head_blk.insts, want_check, "step {k} check insts");
        assert_eq!(
            head_blk.term,
            Term::CondBr(Arg::Local(want_holds), ok.clone(), fail.clone()),
            "step {k} check term"
        );
        assert_eq!(blk(&ok).term, Term::Ret(vec![Arg::Int(0); g.rets.len()]));
        assert_eq!(blk(&fail).term, Term::Beyond);
        for b in &g.blocks {
            let into_at = match &b.term {
                Term::Br(t) => t == at,
                Term::CondBr(_, t, e) => t == at || e == at,
                Term::Ret(_) | Term::Beyond => false,
            };
            assert!(
                !into_at,
                "step {k}: `%{}` still jumps directly to `%{at}`",
                b.label
            );
        }

        let at_params: Vec<&str> = g
            .params
            .iter()
            .filter(|p| p.name.starts_with("passes.at."))
            .map(|p| p.name.as_str())
            .collect();
        if k == 0 {
            assert!(
                !s.from_prev && at_params.is_empty(),
                "step 0 params: {at_params:?}"
            );
        } else {
            let prev = &w.steps[k - 1];
            let pname = format!("passes.at.{}", prev.at);
            assert!(s.from_prev, "step {k} must assume prev");
            assert_eq!(at_params, vec![pname.as_str()], "step {k} assumed param");
            let (mut want_prev, prev_holds) = expected_step_test(prev, Arg::Local(pname));
            want_prev.push(Ins {
                name: None,
                width: 0,
                kind: Kind::Assume(Arg::Local(prev_holds)),
            });
            let prev_insts = &blk(&prev.at).insts;
            assert_eq!(
                prev_insts[..want_prev.len()],
                want_prev[..],
                "step {k} prev assumption at `%{}`",
                prev.at
            );
        }
        if matches!(k, 0 | 1 | 25 | 33) {
            let cs = step_lemma(&f, &l, w, k, "gcd").expect("step encodes");
            assert_non_vacuous_beyond(&cs.query, &format!("step {k}"));
        }
    }

    let gw = whole_func(&f, &l, w).expect("whole func");
    let gw_blk = |lbl: &str| {
        gw.blocks
            .iter()
            .find(|b| b.label == lbl)
            .unwrap_or_else(|| panic!("whole_func: no block `%{lbl}`"))
    };
    for (k, s) in w.steps.iter().enumerate() {
        let pname = format!("passes.at.{}", s.at);
        assert!(
            gw.params.iter().any(|p| p.name == pname),
            "whole_func missing param `{pname}` for step {k}"
        );
        let (mut want_s, s_holds) = expected_step_test(s, Arg::Local(pname));
        want_s.push(Ins {
            name: None,
            width: 0,
            kind: Kind::Assume(Arg::Local(s_holds)),
        });
        let insts = &gw_blk(&s.at).insts;
        assert_eq!(
            insts[..want_s.len()],
            want_s[..],
            "whole_func step {k} assumption at `%{}`",
            s.at
        );
    }
    assert!(
        gw_blk("bb11~32~beyond").insts.contains(&Ins {
            name: None,
            width: 0,
            kind: Kind::Assume(Arg::Int(0)),
        }),
        "bb11~32~beyond must assume 0"
    );
    let le_insts: Vec<_> = gw
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(move |i| (b, i)))
        .filter(|(_, i)| {
            i.name
                .as_deref()
                .is_some_and(|n| n.starts_with("whole.le."))
        })
        .collect();
    assert!(
        !le_insts.is_empty(),
        "whole_func must emit whole.le.* checks"
    );
    for (b, i) in le_insts {
        assert!(
            matches!(
                &i.kind,
                Kind::Icmp { pred, samesign: false, w: width, b: rhs, .. }
                    if pred == "ule" && *width == 64 && *rhs == Arg::Int(w.n)
            ),
            "whole_func `{}` wrong bound check: {:?}",
            b.label,
            i
        );
        assert_eq!(
            gw_blk(&format!("whole.fail.{}", b.label)).term,
            Term::Beyond
        );
    }
    let cw = whole_certificate(&f, &l, w, "gcd").expect("whole encodes");
    assert_non_vacuous_beyond(&cw.query, "whole_certificate");
    assert!(
        cw.query.contains("(_ bv95 64)"),
        "whole query must check 95"
    );

    let mut dropped = w.clone();
    dropped.blocks.remove(1);
    dropped.counters.remove(1);
    dropped.steps.remove(1);
    let err = whole_func(&f, &l, &dropped).expect_err("missing bb8");
    assert!(err.contains("not in the whole-run cap"), "{err}");

    let mut bad_unroll = w.clone();
    bad_unroll.steps[0].unroll.1 = 30;
    let err = step_lemma_func(&f, &l, &bad_unroll, 0).expect_err("wrong unroll");
    assert!(err.contains("not its stated count"), "{err}");

    let mut l_hi = l.clone();
    l_hi.trips[0].passes.as_mut().expect("counted").n = 1 << 32;
    let err = whole_func(&f, &l_hi, w).expect_err("count >= PASS_HI");
    assert!(err.contains("reaches 4294967296"), "{err}");
    let err = step_lemma_func(&f, &l_hi, w, 0).expect_err("step count >= PASS_HI");
    assert!(err.contains("reaches 4294967296"), "{err}");
}

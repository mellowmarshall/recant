//! QF_BV forward-equivalence certificates for Pass 2 hybrid `recant`-vs-`burn`
//! pebbling and break-even `park`/`wake` & `parkz`/`wakez` emission
//! (issues #26, #1, #12).
//!
//! [`forward_equiv`] encodes two loop-free R-MIR modules (`orig` and `pebbled`,
//! calls inlined in `main`) under an entry contract `zero` (one 32-bit mask per
//! variable: every 1 bit in `zero[i]` constrains that bit of `x_i` to 0, so
//! `u32::MAX` constrains clean ancilla `x_i == 0`) into a `QF_BV` SMT-LIB2
//! certificate (`QF_ABV` only when either module touches data memory).
//!
//! Starting from every 32-bit store satisfying `zero` (all variables live),
//! the certificate asserts forward equivalence under sufficient fuel (because
//! [`crate::rmir`] does not model finite fuel exhaustion; encoded runs assume
//! at least the maximum of `orig`'s and `pebbled`'s [`crate::rmir::Run::fuel`]
//! call-depth fuel):
//! - `orig` and `pebbled` agree on whether the forward run finishes (`ok`);
//! - whenever `orig` finishes without stopping, `pebbled` produces the exact
//!   same final 32-bit word and 2-bit park flag on every variable (and data
//!   memory, when present), with `burn v` producing `(_ bv0 32)` matching
//!   `orig`'s restored `0`, and `park`/`wake` & `parkz`/`wakez` preserving
//!   words and leaving every variable live at `end`;
//! - whenever `orig` stops, `pebbled` stops with the same stop code (`SAssert`,
//!   `SParked`, `SNull`, `SMem`, `SHorizon`), catching any spurious `SNull`
//!   from unsound `parkz` or `SParked` from parking a still-read variable.
//!
//! The first `(check-sat)` confirms `zero ∧ orig.ok` is `sat` (never vacuous);
//! the second `(check-sat)` asserts the negated claim, whose `unsat` proves
//! forward equivalence under sufficient fuel for all `2^(32*k)`
//! contract-satisfying inputs.

use crate::cert::{Certificate, Claim, two_checks};
use crate::machine::{self, Mem};
use crate::rmir::{self, EncodeError, Target};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_mir::ir::{Dir, Instr, Module};
use recant_mir::wf::Checked;

/// Does `m` contain any `Instr::Mem` instruction in `main` or any procedure?
fn has_mem(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. }))
}

/// `a => b`.
fn implies(a: &str, b: &str) -> String {
    app("=>", &[a, b])
}

/// Assert `zero`'s bitmask contract on declared start words `x`.
fn assert_contract(s: &mut Script, x: &[String], zero: &[u32]) {
    let zero_word = lit(32, 0);
    for (i, &mask) in zero.iter().enumerate() {
        if mask == 0 {
            continue;
        }
        let cond = if mask == u32::MAX {
            eq(&x[i], &zero_word)
        } else {
            eq(
                &app("bvand", &[&x[i], &lit(32, u64::from(mask))]),
                &zero_word,
            )
        };
        s.assert_named(&format!("zero_{i}"), &cond);
    }
}

/// Build a QF_BV forward-equivalence certificate (under sufficient call-depth
/// fuel; finite fuel exhaustion is not modelled by [`crate::rmir`]) for
/// `(orig, pebbled)` under entry contract `zero`.
///
/// Refuses mismatched store sizes, overlong contracts, loops, and recursion
/// with [`EncodeError`].
pub fn forward_equiv(
    orig: &Checked,
    pebbled: &Checked,
    zero: &[u32],
    name: &str,
) -> Result<Certificate, EncodeError> {
    let (a, b) = (orig.module(), pebbled.module());
    if a.vars.len() != b.vars.len() {
        return Err(EncodeError::Malformed {
            proc: a.main.name.clone(),
            msg: format!(
                "{name}: store size changed from {} to {} variables",
                a.vars.len(),
                b.vars.len()
            ),
        });
    }
    let n = a.vars.len();
    if zero.len() > n {
        return Err(EncodeError::Malformed {
            proc: a.main.name.clone(),
            msg: format!(
                "{name}: contract has {} entries for {n} variables",
                zero.len()
            ),
        });
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt pebble forward-equivalence certificate: {name}\n\
         claim: for every 32-bit start store satisfying the entry contract `zero`, \
         `pebbled` finishes iff `orig` finishes, produces the exact same 32-bit words \
         and park flags on all variables when finishing, and stops with the same code otherwise\n\
         the first check-sat (contract and orig.ok) must be sat, the second unsat"
    ));
    let x: Vec<String> = (0..n)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = x.clone();
    let mem = if has_mem(a) || has_mem(b) {
        let size = s.declare("msize", Sort::Bv(32));
        inputs.push(size.clone());
        let array = s.declare("mem_start", Sort::Mem);
        Some(Mem { array, size })
    } else {
        None
    };
    assert_contract(&mut s, &x, zero);
    let live = vec![machine::live(); n];
    let r_orig = rmir::run(
        &mut s,
        orig,
        (Target::Main, Dir::Forward),
        &x,
        (Side::machine(&[], &[], mem.clone()), live.clone()),
        (None, None),
    )?;
    let r_peb = rmir::run(
        &mut s,
        pebbled,
        (Target::Main, Dir::Forward),
        &x,
        (Side::machine(&[], &[], mem), live),
        (None, None),
    )?;
    let mut premises = s.clone();
    premises.assert_named("orig_can_end", &r_orig.ok);

    let mut on_end: Vec<String> = r_orig
        .store
        .iter()
        .zip(&r_peb.store)
        .map(|(u, v)| eq(u, v))
        .collect();
    on_end.extend(r_orig.parks.iter().zip(&r_peb.parks).map(|(u, v)| eq(u, v)));
    if let (Some(ma), Some(mb)) = (&r_orig.mem, &r_peb.mem) {
        on_end.push(eq(ma, mb));
    }
    let claim = and(&[
        eq(&r_orig.ok, &r_peb.ok),
        implies(&r_orig.ok, &and(&on_end)),
        implies(&not(&r_orig.ok), &eq(&r_orig.stop, &r_peb.stop)),
    ]);
    s.assert_named("pebble_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::Pebble,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::lower::lower;
    use recant_mir::wf;
    use recant_opt::park_opt::ParkPrice;
    use recant_opt::pebble::{PebbleCost, pebble, pebble_with_park};

    fn checked_src(src: &str) -> Module {
        lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
    }

    #[test]
    fn emits_pure_qf_bv_two_check_certificate_with_contract_masks() {
        let orig = checked_src(
            "x y acc out
             procedure p
               acc += x * y
             procedure main
               call p;
               out ^= acc;
               uncall p",
        );
        let zero = [0, !0xff, u32::MAX, 0];
        let (peb, r) = pebble(
            &orig,
            &zero,
            &PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
        );
        assert_eq!(r.burns, 1);
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, "unit-p").expect("cert");
        assert_eq!(cert.claim, Claim::Pebble);
        assert_eq!(cert.inputs, vec!["x0", "x1", "x2", "x3"]);
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"));
        assert!(!cert.query.contains("QF_ABV"));
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2);
        assert_eq!(cert.query.matches("(reset)\n").count(), 1);
        assert!(cert.query.contains(":named zero_1"));
        assert!(cert.query.contains(":named zero_2"));
        assert!(cert.query.contains("(= x2 (_ bv0 32))"));
        assert!(cert.query.contains(":named orig_can_end"));
        assert!(cert.query.contains(":named pebble_differs"));
    }

    #[test]
    fn refuses_mismatched_store_overlong_contract_and_loops() {
        let a = checked_src("x y\nprocedure main\n  x += y");
        let b = checked_src("x y z\nprocedure main\n  x += y");
        let (ca, cb) = (wf::check(&a).expect("wf"), wf::check(&b).expect("wf"));
        assert!(matches!(
            forward_equiv(&ca, &cb, &[], "mismatch"),
            Err(EncodeError::Malformed { .. })
        ));
        assert!(matches!(
            forward_equiv(&ca, &ca, &[0, 0, 0], "overlong"),
            Err(EncodeError::Malformed { .. })
        ));
        let looped = checked_src(
            "x k
             procedure main
               from k == 0 do x += 1 loop k += 1 until k == 3",
        );
        let cl = wf::check(&looped).expect("wf");
        assert!(matches!(
            forward_equiv(&cl, &cl, &[], "looped"),
            Err(EncodeError::Loop { .. })
        ));
    }

    #[test]
    fn emits_pure_qf_bv_certificate_for_combined_burn_park_and_parkz() {
        let orig = checked_src(
            "x live_idle acc out
             procedure p
               acc += x * x;
               acc += x + 1;
               acc += x + 2;
               acc += x + 3;
               acc += x + 4
             procedure main
               call p;
               out ^= acc + live_idle;
               uncall p",
        );
        let zero = [0, 0, u32::MAX, u32::MAX];
        let (peb, r) = pebble_with_park(
            &orig,
            &zero,
            &PebbleCost::burn_ratio(3),
            &ParkPrice::uniform(1, 2),
        );
        assert_eq!(r.burns, 1, "{r:?}");
        assert!(r.peak_parks >= 1 && r.zero_parks >= 1, "{r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, "unit-burn-park").expect("cert");
        assert_eq!(cert.claim, Claim::Pebble);
        assert!(cert.query.starts_with("(set-logic QF_BV)\n"));
        assert!(!cert.query.contains("QF_ABV"));
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2);
    }

    #[test]
    fn a_memory_swap_before_the_call_pair_names_each_memory_once() {
        let orig = checked_src(
            "x0 x1 x2 h out
             array a[4]
             procedure p
               h += x0 * x1;
               h += x1 * x2;
               h += x2 * x0
             procedure main
               x2 <=> a[1];
               call p;
               out ^= h;
               uncall p;
               x2 <=> a[1]",
        );
        let zero = [0, 0, 0, u32::MAX, 0];
        let (peb, r) = pebble(
            &orig,
            &zero,
            &PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
        );
        assert_eq!(r.burns, 1, "{r:?}");
        let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&peb).expect("wf"));
        let cert = forward_equiv(&ca, &cb, &zero, "unit-mem").expect("cert");
        assert!(cert.query.contains("QF_ABV"));
        assert!(cert.query.contains("(declare-const mem_start "));
        for part in cert.query.split("(reset)\n") {
            let mut names: Vec<&str> = part
                .lines()
                .filter_map(|l| {
                    l.strip_prefix("(declare-const ")
                        .or_else(|| l.strip_prefix("(define-fun "))
                })
                .filter_map(|l| l.split_whitespace().next())
                .collect();
            let n = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), n, "a name is declared twice");
        }
    }
}

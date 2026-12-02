//! The `lower` certificate: a loop-free procedure's R-MIR, run whole (the
//! encoding of `crate::rmir`, calls inlined), against core.bend's `exec` of
//! its core terms (`crate::core_exec`), forward and backward (crate README,
//! Slice 5).
//!
//! **Fuel.** The R-MIR encoding is a run with at least its fuel need (one,
//! plus one per level of calls); the core run is encoded with exactly that
//! fuel, which the core terms must need too (checked in code). The claim
//! then also says that the core run never stops with `SFuel`. With less
//! fuel, the `lower-sim` certificate's argument applies. A loop-free run
//! meets no loop, so the iteration budget plays no part.

use crate::cert::{Certificate, Claim, two_checks};
use crate::core_exec::{self, Exec, Out};
use crate::core_terms::{inv, read};
use crate::machine::{self, Code, Mem};
use crate::rmir::{self, Start, Target};
use crate::sim_lower::{LowerError, body, uses_machine};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_syntax::lower::CoreTerms;

/// The claim of [`lower`].
macro_rules! lower_claim {
    () => {
        "For every store x (its words, and in a program with memory or park flags its park flags, data memory and msize): the R-MIR run of the procedure from x ends exactly when core.bend's exec of its core terms from x (with the fuel the run needs, one plus one per level of calls) ends, with the same store (words, park flags and memory), and otherwise both stop for the same reason, never SFuel; and the same for the backward R-MIR run against exec of the terms' inverse (core.bend inv)."
    };
}

/// The `lower` certificate of `target`: its R-MIR in `c` against its core
/// terms `terms`.
#[doc = lower_claim!()]
/// The premise, which must be `sat`, is that each R-MIR run can end; a run
/// that must stop (`crate::machine::must_stop`: a wake after a park in the
/// other mode, an `unburn`, on every path) is asked only to stop with a
/// park or horizon stop, and is named in the query.
/// A procedure with a loop or a recursive call (in it or a callee) is
/// refused (`lower-sim` covers it).
pub fn lower(
    terms: &CoreTerms,
    c: &Checked,
    target: Target,
    name: &str,
) -> Result<Certificate, LowerError> {
    let core = read(terms)?;
    let fwd = body(&core, target)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lower certificate: {name}\nclaim: {}\nthe first check-sat (each run can end; a run that must stop, named below, stops with a park or horizon stop) must be sat, the second unsat",
        lower_claim!()
    ));
    let (mut claims, mut ends, mut inputs) = (Vec::new(), Vec::new(), Vec::new());
    let mut must = Vec::new();
    for (tag, dir, term) in [
        ("x", Dir::Forward, fwd.clone()),
        ("y", Dir::Backward, inv(fwd)),
    ] {
        let x: Vec<String> = (0..core.vars)
            .map(|i| s.declare(&format!("{tag}{i}"), Sort::Bv(32)))
            .collect();
        inputs.extend(x.iter().cloned());
        let (r, start) = match uses_machine(&core, c.module()) {
            true => {
                let parks: Vec<String> = (0..core.vars)
                    .map(|i| s.declare(&format!("{tag}p{i}"), machine::PARK))
                    .collect();
                let size = s.declare(&format!("{tag}msize"), Sort::Bv(32));
                inputs.extend(parks.iter().cloned());
                inputs.push(size.clone());
                // an array is not a model value the counterexample reader takes
                let array = s.declare(&format!("{tag}m"), Sort::Mem);
                let mem = Mem { array, size };
                let st = Start {
                    words: x.clone(),
                    parks: parks.clone(),
                    mem: mem.clone(),
                };
                let r = rmir::encode_machine(&mut s, c, target, dir, &st)?;
                (r, Out::with(x, parks, Some(mem)))
            }
            false => (rmir::encode(&mut s, c, target, dir, &x)?, Out::start(x)),
        };
        let need = Exec::new(&core, &mut s).need(&term).ok_or_else(|| {
            LowerError::Shape(format!(
                "{name}: the core terms have a loop or a recursive call that the R-MIR has not"
            ))
        })?;
        if need != r.fuel {
            return Err(LowerError::Shape(format!(
                "{name}: the core terms need fuel {need}, the R-MIR run {}",
                r.fuel
            )));
        }
        let o = core_exec::run(&mut s, &core, (need, 0), &term, start)?;
        let mut same = vec![
            eq(&r.ok, &o.ok),
            app("=>", &[&not(&o.ok), &not(&eq(&o.stop, &Code::Fuel.lit()))]),
            app("=>", &[&not(&r.ok), &eq(&r.stop, &o.stop)]),
        ];
        let mut stores: Vec<String> = r
            .store
            .iter()
            .zip(&o.store)
            .map(|(a, b)| eq(a, b))
            .collect();
        stores.extend(
            (r.parks.iter().zip(&o.parks))
                .filter(|(a, b)| a != b)
                .map(|(a, b)| eq(a, b)),
        );
        if let (Some(a), Some(b)) = (&r.mem, &o.mem)
            && *a != b.array
        {
            stores.push(eq(a, &b.array));
        }
        same.push(app("=>", &[&r.ok, &and(&stores)]));
        claims.push(and(&same));
        ends.push(match r.must_stop {
            true => {
                must.push(format!("{dir:?}"));
                machine::stops_as_it_must(&r.stop)
            }
            false => r.ok,
        });
    }
    let premise = match must.is_empty() {
        true => "each_run_can_end",
        false => {
            s.comment(&format!("runs that must stop: {}", must.join(", ")));
            "each_run_can_end_or_stops_as_it_must"
        }
    };
    let mut premises = s.clone();
    premises.assert_named(premise, &and(&ends));
    s.assert_named("lower_differs", &not(&and(&claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Lower,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

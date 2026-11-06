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
use crate::core_exec::{self, Exec};
use crate::core_terms::{inv, read};
use crate::rmir::{self, Target};
use crate::sim_lower::{LowerError, body};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_syntax::lower::CoreTerms;

/// The claim of [`lower`].
macro_rules! lower_claim {
    () => {
        "For every store x: the R-MIR run of the procedure from x ends exactly when core.bend's exec of its core terms from x (with the fuel the run needs, one plus one per level of calls) ends, with the same store, and the core run never stops with SFuel; and the same for the backward R-MIR run against exec of the terms' inverse (core.bend inv)."
    };
}

/// The `lower` certificate of `target`: its R-MIR in `c` against its core
/// terms `terms`.
#[doc = lower_claim!()]
/// The premise, which must be `sat`, is that both R-MIR runs can end.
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
        "recant-smt lower certificate: {name}\nclaim: {}\nthe first check-sat (both runs can end) must be sat, the second unsat",
        lower_claim!()
    ));
    let (mut claims, mut ends, mut inputs) = (Vec::new(), Vec::new(), Vec::new());
    for (tag, dir, term) in [
        ("x", Dir::Forward, fwd.clone()),
        ("y", Dir::Backward, inv(fwd)),
    ] {
        let x: Vec<String> = (0..core.vars)
            .map(|i| s.declare(&format!("{tag}{i}"), Sort::Bv(32)))
            .collect();
        inputs.extend(x.iter().cloned());
        let r = rmir::encode(&mut s, c, target, dir, &x)?;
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
        let o = core_exec::run(&mut s, &core, (need, 0), &term, x)?;
        let mut same = vec![eq(&r.ok, &o.ok), app("=>", &[&not(&o.ok), &o.assert])];
        let stores: Vec<String> = r
            .store
            .iter()
            .zip(&o.store)
            .map(|(a, b)| eq(a, b))
            .collect();
        same.push(app("=>", &[&r.ok, &and(&stores)]));
        claims.push(and(&same));
        ends.push(r.ok);
    }
    let mut premises = s.clone();
    premises.assert_named("both_runs_can_end", &and(&ends));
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

use super::Query;
use crate::cert::{Certificate, Claim, LiftError, each_check};
use crate::lift_split::Halves;
use crate::sim_invert::{Mirror, mirrored};
use crate::sim_lift_mem::Data;
use crate::smtlib::{Script, and};

impl Query<'_> {
    pub(super) fn finish(
        mut self,
        mut s: Script,
        halves: &Halves,
        name: &str,
    ) -> Result<Certificate, LiftError> {
        let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
        let (f, l) = (self.f, self.l);
        // with a run-time store, each block pair cut after each store
        // (`crate::lift_split::pieces`); no other query changes
        let cut = match self.mem.as_ref().is_some_and(Data::written) {
            true => crate::lift_split::pieces(halves),
            false => None,
        };
        if let Some(inverse) = &halves.uncompute {
            let (forward, inverse, labels) = match &cut {
                Some((c, u, ls)) => (c, u, ls.clone()),
                None => (&halves.undone, inverse, halves.labels.clone()),
            };
            let mirror = Mirror {
                forward,
                inverse,
                labels,
                machine: self.mem.is_some(),
            };
            let m = mirrored(&mut s, &mirror, "m").map_err(|e| refused(e.to_string()))?;
            self.runs.extend(m.runs);
            self.claims.extend(m.claims);
            self.inputs.extend(m.inputs);
        }
        if !f.slices.is_empty() {
            self.pre.sort_by_key(|(n, _)| !n.contains("slice_"));
        }
        for (n, t) in &self.pre {
            s.assert_named(n, t);
        }
        let mut lemmas = crate::rmir_div::used(&mut s, self.div);
        lemmas.extend(self.bound_lemma.take());
        if let Some(calls) = self.calls {
            lemmas.extend(calls.lemmas.iter().cloned());
        }
        if l.guarded_panics || self.calls.is_some() {
            lemmas.push(crate::sim_lift_panic::certificate(f, l, self.calls).map_err(refused)?);
        }
        let mut premises = s.clone();
        premises.assert_named("every_segment_can_run", &and(&self.runs));
        if let Some(mut stepped) =
            crate::lift_store_steps::sim(f, l, name, (&premises, &s, &self.claims, &self.inputs))
        {
            stepped.lemmas.extend(lemmas);
            return Ok(stepped);
        }
        Ok(Certificate {
            lemmas,
            claim: Claim::LiftSim,
            name: name.to_string(),
            query: each_check(&premises, &s, &self.claims),
            inputs: self.inputs,
            refine: None,
        })
    }
}

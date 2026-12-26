use crate::cert::{Certificate, Claim};
use crate::ed2027_cert::obligation;
use crate::machine::Mem;
use crate::rmir::Target;
use crate::rmir_bounded::{BoundedOpts, Trace, encode_observed, has_loop};
use crate::smtlib::{Script, Sort, and, app, eq, lit};
use recant_mir::ir::{Dir, Instr};
use recant_mir::wf::Checked;

/// Law L8 for both directions of a loop-free program. `secret` names
/// data-memory indices, as the front end erases SIMD secrecy and layout.
/// All other memory and all store words are shared. Both runs include
/// failing paths, with observations cut off at the first stop.
pub fn noninterference(c: &Checked, msize: u32, secret: &[u32]) -> Result<Certificate, String> {
    let m = c.module();
    if !m.uses_memory() || secret.is_empty() || secret.iter().any(|&i| i >= msize) {
        return Err("expected secret lanes in the declared memory".into());
    }
    if has_loop(m)
        || m.procs
            .iter()
            .chain([&m.main])
            .flat_map(|p| &p.blocks)
            .flat_map(|b| &b.body)
            .any(|i| matches!(i, Instr::Flag { .. }))
    {
        return Err("trace checking requires loop-free R-MIR without flags".into());
    }
    let mut s = Script::new();
    let words: Vec<_> = (0..m.vars.len())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let public = s.declare("public", Sort::Mem);
    let mut arrays = [public.clone(), public];
    let mut seen = std::collections::BTreeSet::new();
    for &i in secret {
        if !seen.insert(i) {
            return Err("duplicate secret memory index".into());
        }
        for (array, prefix) in arrays.iter_mut().zip(["left", "right"]) {
            let v = s.declare(&format!("{prefix}{i}"), Sort::Bv(32));
            *array = s.define(
                "mem",
                Sort::Mem,
                &app("store", &[array, &lit(32, u64::from(i)), &v]),
            );
            inputs.push(v);
        }
    }
    let mut claims = Vec::new();
    for dir in [Dir::Forward, Dir::Backward] {
        let mut traces = [Trace::new(), Trace::new()];
        for (trace, array) in traces.iter_mut().zip(&arrays) {
            let opts = BoundedOpts {
                target: Target::Main,
                dir,
                start_words: &words,
                start_consts: &vec![None; words.len()],
                mem: Some(Mem {
                    array: array.clone(),
                    size: lit(32, u64::from(msize)),
                }),
                machine: true,
                max_trips: 0,
            };
            encode_observed(&mut s, c, opts, Some(trace)).map_err(|e| e.to_string())?;
        }
        let [left, right] = traces;
        if left.events.len() != right.events.len() || left.events.is_empty() {
            return Err("missing or inconsistent trace sites".into());
        }
        for ((lg, lv), (rg, rv)) in left.events.iter().zip(&right.events) {
            claims.push(eq(lg, rg));
            claims.push(app("=>", &[lg, &eq(lv, rv)]));
        }
    }
    Ok(obligation(
        s,
        Claim::Spec,
        "L8 SIMD traces",
        inputs,
        &and(&claims),
    ))
}

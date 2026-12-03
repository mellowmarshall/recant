use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_ir::Func;
use crate::machine::Code;
use crate::rmir_scall::Sites;
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, or, zext};
use recant_lift::Lifted;
use recant_mir::ir::Dir;
use std::collections::BTreeSet;

pub(crate) fn certificate(
    f: &Func,
    l: &Lifted,
    sites: Option<&Sites>,
) -> Result<Certificate, String> {
    if f.memory.is_some() || !l.headers.is_empty() {
        return Err("panic correspondence needs an acyclic scalar lift".into());
    }
    if f.params.iter().any(|p| p.width > 32) {
        return Err("panic correspondence needs parameters no wider than 32 bits".into());
    }
    let sites = sites.cloned().map(Sites::with_domain_checks);
    let mut s = Script::new();
    s.comment("claim: on defined LLVM runs, a panic corresponds exactly to an R-MIR SAssert");
    crate::llvm_scall::declare(&mut s, f);
    let (env, pre, params) = crate::llvm_walk::params(&mut s, f, "a").map_err(|e| e.to_string())?;
    let llvm = crate::llvm_walk::walk_mode(&mut s, f, "", (0, env, None), (&BTreeSet::new(), true))
        .map_err(|e| e.to_string())?;
    let mut start = params
        .iter()
        .zip(&f.params)
        .map(|(a, p)| zext(32 - p.width, a))
        .collect::<Vec<_>>();
    start.resize(l.module.vars.len(), lit(32, 0));
    let checked = l.checked().map_err(|e| format!("{e:?}"))?;
    let run = crate::rmir_div::encode(
        &mut s,
        &checked,
        (crate::rmir::Target::Main, Dir::Forward),
        &start,
        (None, sites.as_ref()),
    )
    .map_err(|e| e.to_string())?;
    for (n, t) in pre.iter().chain(&llvm.pre) {
        s.assert_named(n, t);
    }
    let panic = s.define("panic_taken", Sort::Bool, &or(&llvm.panics));
    let premises = s.clone();
    let goal = and(&[
        eq(&not(&run.ok), &panic),
        app("=>", &[&panic, &eq(&run.stop, &Code::Assert.lit())]),
        not(&or(&llvm.beyond)),
    ]);
    s.assert_named("panic_disagrees", &not(&goal));
    Ok(Certificate {
        claim: Claim::LiftSim,
        name: format!("{}: panic correspondence", f.name),
        query: two_checks(&premises, &s),
        inputs: params,
        lemmas: Vec::new(),
        refine: None,
    })
}

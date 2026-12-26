#![doc = "Live Z3 `QF_BV`/`QF_ABV` translation-validation certificates for Pass 3 `--opt-sched` scheduling rewrites: whole-module forward and backward equivalence on loop-free modules and per-unit block/inlined-call/assertion-chain equivalence on modules with loops or untouched I/O."]

use crate::cert::{self, Certificate, Claim, Outcome, two_checks};
use crate::cert_cache::Cache;
use crate::machine::{self, Mem};
use crate::pebble;
use crate::rewrite_cert;
use crate::rewrite_cert_park as park_cert;
use crate::rmir::{self, EncodeError, Target};
use crate::rmir_state::Side;
use crate::sched_cert_encode::inlined_block_certs;
use crate::sched_cert_units::{chain_certs, has_io};
use crate::smtlib::{Script, Sort, and, app, eq, not};
use crate::solver::Z3;
use recant_mir::ir::{Dir, Instr, Link, Module, Proc};
use recant_mir::wf::{self, Checked};
use recant_opt::sched::guards::{self, Chain};
use std::collections::HashSet;
use std::sync::Arc;

fn has_mem(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .any(|i| matches!(i, Instr::Mem { .. }))
}

fn module_needs_backward(m: &Module) -> bool {
    m.procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| &p.blocks)
        .any(|b| {
            matches!(b.head, Link::Fork(_))
                || matches!(b.tail, Link::Fork(_))
                || b.body.iter().any(|i| {
                    matches!(i, Instr::Flag { .. } | Instr::Mem { .. })
                        || matches!(i, Instr::Update { e, .. } if e.can_assert())
                })
        })
}

#[doc = "Build a whole-module `Claim::Sched` forward-equivalence certificate proving `after` equals `before` on all inputs satisfying `zero`."]
pub fn forward_equiv(
    before: &Checked,
    after: &Checked,
    zero: &[u32],
    name: &str,
) -> Result<Certificate, EncodeError> {
    if before.module().vars != after.module().vars {
        return Err(EncodeError::Malformed {
            proc: before.module().main.name.clone(),
            msg: "the schedule changed store variables".into(),
        });
    }
    let mut cert = pebble::forward_equiv(before, after, zero, name)?;
    cert.claim = Claim::Sched;
    Ok(cert)
}

#[doc = "Build a whole-module `Claim::Sched` backward-equivalence certificate proving `after` equals `before` in `Dir::Backward` across all 32-bit start stores."]
pub fn backward_equiv(
    before: &Checked,
    after: &Checked,
    name: &str,
) -> Result<Certificate, EncodeError> {
    let (a, b) = (before.module(), after.module());
    if a.vars != b.vars {
        return Err(EncodeError::Malformed {
            proc: a.main.name.clone(),
            msg: "the schedule changed store variables".into(),
        });
    }
    let n = a.vars.len();
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt sched backward-equivalence certificate: {name}\n\
         claim: in Dir::Backward from every live 32-bit start store, `after` finishes iff `before` finishes, produces identical store/flags/memory on finish, and stops with the same code otherwise"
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
    let live = vec![machine::live(); n];
    let r_orig = rmir::run(
        &mut s,
        before,
        (Target::Main, Dir::Backward),
        &x,
        (Side::machine([], &[], mem.clone()), live.clone()),
        (None, None),
    )?;
    let r_after = rmir::run(
        &mut s,
        after,
        (Target::Main, Dir::Backward),
        &x,
        (Side::machine([], &[], mem), live),
        (None, None),
    )?;
    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let mut premises = s.clone();
    if r_orig.must_stop {
        premises.assert_named("orig_stops", &not(&r_orig.ok));
    } else {
        premises.assert_named("orig_can_end", &r_orig.ok);
    }
    let mut on_end: Vec<String> = r_orig
        .store
        .iter()
        .zip(&r_after.store)
        .map(|(u, v)| eq(u, v))
        .collect();
    on_end.extend(
        r_orig
            .parks
            .iter()
            .zip(&r_after.parks)
            .map(|(u, v)| eq(u, v)),
    );
    if let (Some(ma), Some(mb)) = (&r_orig.mem, &r_after.mem) {
        on_end.push(eq(ma, mb));
    }
    let claim = and(&[
        eq(&r_orig.ok, &r_after.ok),
        app("=>", &[&r_orig.ok, &and(&on_end)]),
        app("=>", &[&not(&r_orig.ok), &eq(&r_orig.stop, &r_after.stop)]),
    ]);
    s.assert_named("sched_bwd_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::Sched,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

#[doc = "Build `Claim::Sched` certificates for `after` against `before`: whole-module forward (and backward when flags, memory, forks, or partial ops exist) equivalence for loop-free I/O-free modules, falling back to sound per-unit block/inlined-call/assertion-chain certificates when the module has loops, recursion, or untouched I/O."]
pub fn certify_module(
    before: &Checked,
    after: &Checked,
    zero: &[u32],
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    let (ma, mb) = (before.module(), after.module());
    if ma.vars != mb.vars {
        return Err(EncodeError::Malformed {
            proc: ma.main.name.clone(),
            msg: "the schedule changed store variables".into(),
        });
    }
    if park_cert::parks(ma) || park_cert::parks(mb) {
        park_cert::checked(before, after)?;
    }
    match forward_equiv(before, after, zero, name) {
        Ok(fwd) => {
            let mut out = vec![fwd];
            if module_needs_backward(ma) || module_needs_backward(mb) {
                out.push(backward_equiv(before, after, &format!("{name} backward"))?);
            }
            Ok(out)
        }
        Err(
            EncodeError::Loop { .. }
            | EncodeError::Recursion { .. }
            | EncodeError::Unencoded { .. },
        ) => changed_unit_certs(before, after, name),
        Err(e) => Err(e),
    }
}

#[doc = "Build per-changed-block and per-changed-assertion-diamond-chain `Claim::Sched` certificates for `after` against `before`."]
pub fn changed_unit_certs(
    before: &Checked,
    after: &Checked,
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    let (ma, mb) = (before.module(), after.module());
    if ma.vars != mb.vars || ma.procs.len() != mb.procs.len() {
        return Err(EncodeError::Malformed {
            proc: ma.main.name.clone(),
            msg: "the schedule changed the store or procedure table".into(),
        });
    }
    let module_parks = park_cert::parks(ma) || park_cert::parks(mb);
    if module_parks {
        park_cert::checked(before, after)?;
    }
    let mut plain = ma.clone();
    let mut out = Vec::new();
    let pa: Vec<&Proc> = ma.procs.iter().chain([&ma.main]).collect();
    let pb: Vec<&Proc> = mb.procs.iter().chain([&mb.main]).collect();
    for (k, (&p, &q)) in pa.iter().zip(&pb).enumerate() {
        if p.name != q.name || p.blocks.len() != q.blocks.len() || p.borrowed != q.borrowed {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: "the schedule changed procedure name, borrowed slots, or block count".into(),
            });
        }
        let mut chained = HashSet::new();
        for chain in guards::chains(p) {
            chained.extend(chain.members.iter().copied());
            let changed = chain.members.iter().any(|&b| p.blocks[b] != q.blocks[b])
                || chain
                    .arms
                    .iter()
                    .flatten()
                    .any(|&a| p.blocks[a] != q.blocks[a]);
            if changed {
                let cname = format!("{name} {} chain b{}", p.name, chain.members[0]);
                out.extend(chain_certs(ma, mb, (p, q), &chain, &cname, module_parks)?);
            }
        }
        for (bi, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if Arc::ptr_eq(x, y) || x == y || chained.contains(&bi) {
                continue;
            }
            if has_io(x) || has_io(y) {
                let single = Chain {
                    members: vec![bi],
                    arms: Vec::new(),
                };
                let cname = format!("{name} {} b{bi} io-cut", p.name);
                out.extend(chain_certs(ma, mb, (p, q), &single, &cname, module_parks)?);
            } else if x.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
                let cname = format!("{name} {} b{bi} inlined", p.name);
                match inlined_block_certs(ma, mb, &p.name, x, y, module_parks, &cname) {
                    Ok(certs) => out.extend(certs),
                    Err(
                        EncodeError::Loop { .. }
                        | EncodeError::Recursion { .. }
                        | EncodeError::Unencoded { .. },
                    ) => {
                        let target = match plain.procs.get_mut(k) {
                            Some(t) => t,
                            None => &mut plain.main,
                        };
                        target.blocks[bi] = y.clone();
                    }
                    Err(e) => return Err(e),
                }
            } else {
                let target = match plain.procs.get_mut(k) {
                    Some(t) => t,
                    None => &mut plain.main,
                };
                target.blocks[bi] = y.clone();
            }
        }
    }
    if plain != *ma {
        let cp = wf::check(&plain).map_err(|e| EncodeError::Malformed {
            proc: ma.main.name.clone(),
            msg: format!("scheduled block is not well formed: {e:?}"),
        })?;
        for mut c in rewrite_cert::rewrite(before, &cp, name)? {
            c.claim = Claim::Sched;
            out.push(c);
        }
    }
    if out.is_empty() && ma != mb {
        return Err(EncodeError::Malformed {
            proc: ma.main.name.clone(),
            msg: "schedule changed module outside certified units".into(),
        });
    }
    Ok(out)
}

#[doc = "Prove `after` semantically equivalent to `before` in live Z3 under `zero` and `rlimit`, returning `Ok(())` only when every generated certificate yields `Outcome::Proved`."]
pub fn prove(
    z3: &Z3,
    before: &Module,
    after: &Module,
    zero: &[u32],
    name: &str,
    rlimit: u64,
) -> Result<(), String> {
    if before == after {
        return Ok(());
    }
    let ca = wf::check(before).map_err(|e| format!("before wf: {e:?}"))?;
    let cb = wf::check(after).map_err(|e| format!("after wf: {e:?}"))?;
    let certs = certify_module(&ca, &cb, zero, name).map_err(|e| e.to_string())?;
    if certs.is_empty() {
        return Err(format!(
            "{name}: schedule changed module but produced no certificates"
        ));
    }
    let cache = Cache::standard();
    for c in certs {
        match cert::prove_in(z3, &cache, &c, rlimit)?.outcome {
            Outcome::Proved => {}
            Outcome::Refuted(_) => {
                return Err(format!("{}: refuted by Z3 counterexample", c.name));
            }
            Outcome::Vacuous => {
                return Err(format!("{}: vacuous certificate premises", c.name));
            }
            Outcome::Unknown(why) => {
                return Err(format!(
                    "{}: undecided within rlimit {rlimit} ({why})",
                    c.name
                ));
            }
        }
    }
    Ok(())
}

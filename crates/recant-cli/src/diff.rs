#![doc = "Compare source revisions on the same input vectors."]

#[path = "diff_input.rs"]
mod input;
#[path = "diff_measure.rs"]
mod measure;
#[path = "diff_render.rs"]
mod render;

use crate::args::{Cmd, EnergyOpts, Engine, RunOpts};
use crate::check_prove::{Proofs, prove_file};
use crate::exit::Exit;
use crate::stages::{self, fail};
use input::Input;
use recant_ast::runs::Run;
use recant_mir::ir::Module;
use std::collections::{BTreeMap, BTreeSet};

#[doc = "Arguments for recant diff."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    base: String,
    target: String,
    json: bool,
    markdown: bool,
    params: Option<String>,
    prove: bool,
    opt: bool,
    store: Option<Vec<u32>>,
    sets: Vec<crate::named_store::Set>,
}

pub(crate) fn parse(rest: &[String]) -> Result<Option<Cmd>, String> {
    if matches!(rest, [f] if f == "--help" || f == "-h") {
        return Ok(None);
    }
    let mut a = Args {
        base: String::new(),
        target: String::new(),
        json: false,
        markdown: false,
        params: None,
        prove: false,
        opt: false,
        store: None,
        sets: Vec::new(),
    };
    let mut specs = Vec::new();
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    let mut only_files = false;
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        if arg == "--" && !only_files {
            only_files = true;
        } else if only_files || !arg.starts_with('-') || arg == "-" {
            files.push(arg.clone());
        } else {
            if arg != "--set" && !seen.insert(arg) {
                return Err(format!("`{arg}` is given twice"));
            }
            match arg.as_str() {
                "--json" => a.json = true,
                "--markdown" => a.markdown = true,
                "--prove" => a.prove = true,
                "--opt" => a.opt = true,
                "--params" => a.params = Some(it.next().ok_or("--params needs a value")?.clone()),
                "--set" => specs.push(it.next().ok_or("--set needs a value")?.as_str()),
                "--store" => {
                    let v = it.next().ok_or("--store needs a value")?;
                    let words = recant_ast::runs::store(v).map_err(|e| format!("--store: {e}"))?;
                    a.store = Some(words);
                }
                _ => return Err(format!("`diff` takes no flag `{arg}`")),
            }
        }
    }
    if a.json && a.markdown {
        return Err("choose --json or --markdown".into());
    }
    a.sets = crate::named_store::sets(specs, a.store.is_some())?;
    let [base, target] = files.as_slice() else {
        return Err("diff needs BASE and TARGET".into());
    };
    a.base.clone_from(base);
    a.target.clone_from(target);
    Ok(Some(Cmd::Diff(a)))
}

#[derive(Clone, Debug)]
enum Value {
    Count(u64),
    Number(f64),
    Text(String),
    Missing,
}

type Metrics = BTreeMap<String, Value>;

#[derive(Default)]
struct Side {
    totals: Metrics,
    procedures: BTreeMap<String, Metrics>,
}

struct Report {
    base: Side,
    target: Side,
    vectors: Vec<RunOpts>,
    target_vectors: Vec<RunOpts>,
    energy_runs: usize,
    params: String,
    proof: Option<(Proofs, Proofs)>,
}

fn lines(i: &Input) -> Result<Vec<Run>, Exit> {
    crate::named_runs::runs(&i.file, &i.src)
        .map_err(|e| fail(Exit::Diagnostics, format!("{}: {e}", i.file)))
}

fn explicit(store: Option<Vec<u32>>) -> RunOpts {
    RunOpts {
        store,
        fuel: recant_ast::runs::DEFAULT_FUEL,
        budget: recant_ast::runs::DEFAULT_BUDGET,
        steps: recant_emu::step::DEFAULT_STEPS,
        engine: Engine::Mir,
        backward: false,
    }
}

fn vectors(a: &[Run], b: &[Run]) -> Vec<RunOpts> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in a.iter().chain(b) {
        if seen.insert((r.start.clone(), r.fuel, r.budget)) {
            out.push(RunOpts {
                store: Some(r.start.clone()),
                fuel: r.fuel,
                budget: r.budget,
                steps: recant_emu::step::DEFAULT_STEPS,
                engine: Engine::Mir,
                backward: false,
            });
        }
    }
    if out.is_empty() {
        out.push(explicit(None));
    }
    out
}

fn proofs(i: &Input, lines: &[Run]) -> Result<Proofs, Exit> {
    let p = prove_file(&i.file, &i.src, lines);
    if let Some(error) = &p.error {
        return Err(fail(Exit::Diagnostics, format!("--prove: {error}")));
    }
    Ok(p)
}

fn starts(
    a: &Args,
    (base, bm, bl): (&Input, &Module, &[Run]),
    (target, tm, tl): (&Input, &Module, &[Run]),
) -> Result<(Vec<RunOpts>, Vec<RunOpts>), Exit> {
    if a.store.is_some() {
        let v = vec![explicit(a.store.clone())];
        return Ok((v.clone(), v));
    }
    if !a.sets.is_empty() {
        let side = |name: &str, spec: &str, i: &Input, m: &Module| {
            let on = format!("on {name} {spec}: ");
            crate::named_store::resolve_on(&on, &i.file, m, &a.sets, &explicit(None))
        };
        let b = side("BASE", &a.base, base, bm)?;
        return Ok((vec![b], vec![side("TARGET", &a.target, target, tm)?]));
    }
    if bm.vars.len() != tm.vars.len() && (!bl.is_empty() || !tl.is_empty()) {
        return Err(fail(
            Exit::Usage,
            format!(
                "cannot share // run: vectors across mismatched store widths ({} vs {} variables)",
                bm.vars.len(),
                tm.vars.len()
            ),
        ));
    }
    let v = vectors(bl, tl);
    Ok((v.clone(), v))
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let base = Input::load(&a.base)?;
    let target = Input::load(&a.target)?;
    let (bl, tl) = (lines(&base)?, lines(&target)?);
    let bm = stages::module(&base.file, &base.src, a.opt)?;
    let tm = stages::module(&target.file, &target.src, a.opt)?;
    let (vectors, target_vectors) = starts(a, (&base, &bm, &bl), (&target, &tm, &tl))?;
    let (params, pfile) = crate::profile_energy::params(&EnergyOpts {
        params: a.params.clone(),
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let proof = if a.prove {
        Some((proofs(&base, &bl)?, proofs(&target, &tl)?))
    } else {
        None
    };
    let (base, br) = measure::measure(&base, &bm, &vectors, a.opt)?;
    let (target, tr) = measure::measure(&target, &tm, &target_vectors, a.opt)?;
    let eligible: Vec<bool> = br
        .iter()
        .zip(&tr)
        .map(|(b, t)| {
            b.profile.rmir.finished()
                && b.profile.pisa.finished()
                && t.profile.rmir.finished()
                && t.profile.pisa.finished()
        })
        .collect();
    let mut report = Report {
        base,
        target,
        energy_runs: eligible.iter().filter(|&&v| v).count(),
        vectors,
        target_vectors,
        params: pfile,
        proof,
    };
    measure::dynamic(&mut report.base, &br, &eligible, &params)?;
    measure::dynamic(&mut report.target, &tr, &eligible, &params)?;
    stages::say(&if a.json {
        render::json(a, &report)
    } else {
        render::table(a, &report)
    })?;
    Ok(Exit::Ok)
}

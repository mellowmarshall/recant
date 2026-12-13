#![doc = "Compare source revisions on the same input vectors."]

#[path = "diff_gate.rs"]
mod gate;
#[path = "diff_input.rs"]
mod input;
#[path = "diff_measure.rs"]
mod measure;
#[path = "diff_render.rs"]
mod render;

use crate::args::{Cmd, EnergyOpts, Engine, RunOpts};
use crate::bench::args::Pct;
use crate::check_prove::{Proofs, prove_contracted};
use crate::exit::Exit;
use crate::stages::{self, fail};
use input::{DiffCache, Input};
use recant_ast::contracts::Contracted;
use recant_ast::runs::Run;
use std::collections::{BTreeMap, BTreeSet};

#[doc = "Arguments for recant diff."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    base: String,
    target: String,
    base_stdin: bool,
    target_stdin: bool,
    stdin_filepath: Option<String>,
    json: bool,
    markdown: bool,
    params: Option<String>,
    prove: bool,
    opt: bool,
    store: Option<Vec<u32>>,
    sets: Vec<crate::named_store::Set>,
    fuel: Option<u32>,
    budget: Option<u32>,
    steps: Option<u64>,
    fail_on_regression: bool,
    max_regression_pct: Option<Pct>,
    zero_burn: bool,
}

impl Args {
    pub(super) fn base_display(&self) -> &str {
        if self.base_stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.base
        }
    }

    pub(super) fn target_display(&self) -> &str {
        if self.target_stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.target
        }
    }
}

pub(crate) fn parse(rest: &[String]) -> Result<Option<Cmd>, String> {
    if matches!(rest, [f] if f == "--help" || f == "-h") {
        return Ok(None);
    }
    let mut a = Args {
        base: String::new(),
        target: String::new(),
        base_stdin: false,
        target_stdin: false,
        stdin_filepath: None,
        json: false,
        markdown: false,
        params: None,
        prove: false,
        opt: false,
        store: None,
        sets: Vec::new(),
        fuel: None,
        budget: None,
        steps: None,
        fail_on_regression: false,
        max_regression_pct: None,
        zero_burn: false,
    };
    let mut specs = Vec::new();
    let mut files: Vec<(String, bool)> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut only_files = false;
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        if arg == "--" && !only_files {
            only_files = true;
        } else if only_files || !arg.starts_with('-') || arg == "-" {
            files.push((arg.clone(), only_files));
        } else {
            if arg != "--set" && !seen.insert(arg) {
                return Err(format!("`{arg}` is given twice"));
            }
            match arg.as_str() {
                "--json" => a.json = true,
                "--markdown" => a.markdown = true,
                "--prove" => a.prove = true,
                "--opt" => a.opt = true,
                "--zero-burn" => a.zero_burn = true,
                "--fail-on-regression" => a.fail_on_regression = true,
                "--max-regression-pct" => {
                    let v = it.next().ok_or("--max-regression-pct needs a value")?;
                    a.max_regression_pct = Some(match v.parse::<f64>() {
                        Ok(p) if p.is_finite() && p >= 0.0 => Pct(p.abs()),
                        _ => {
                            return Err(format!(
                                "--max-regression-pct: `{v}` is not a finite percentage of at least 0"
                            ));
                        }
                    });
                }
                "--params" => a.params = Some(it.next().ok_or("--params needs a value")?.clone()),
                "--stdin-filepath" => {
                    let v = it.next().ok_or("--stdin-filepath needs a non-empty PATH")?;
                    if v.is_empty() || v.starts_with('-') {
                        return Err("--stdin-filepath needs a non-empty PATH".into());
                    }
                    a.stdin_filepath = Some(v.clone());
                }
                "--set" => specs.push(it.next().ok_or("--set needs a value")?.as_str()),
                "--store" => {
                    let v = it.next().ok_or("--store needs a value")?;
                    let words = recant_ast::runs::store(v).map_err(|e| format!("--store: {e}"))?;
                    a.store = Some(words);
                }
                "--fuel" => {
                    let v = it.next().ok_or("--fuel needs a value")?;
                    a.fuel = Some(recant_ast::runs::word(v).map_err(|e| format!("--fuel: {e}"))?);
                }
                "--budget" => {
                    let v = it.next().ok_or("--budget needs a value")?;
                    a.budget =
                        Some(recant_ast::runs::word(v).map_err(|e| format!("--budget: {e}"))?);
                }
                "--steps" => {
                    let v = it.next().ok_or("--steps needs a value")?;
                    a.steps = Some(u64::from(
                        recant_ast::runs::word(v).map_err(|e| format!("--steps: {e}"))?,
                    ));
                }
                _ => return Err(format!("`diff` takes no flag `{arg}`")),
            }
        }
    }
    if a.json && a.markdown {
        return Err("choose --json or --markdown".into());
    }
    if a.max_regression_pct.is_some() && !a.fail_on_regression {
        return Err("--max-regression-pct requires --fail-on-regression".into());
    }
    a.sets = crate::named_store::sets(specs, a.store.is_some())?;
    for (path, _) in &a.sets {
        crate::named_store::parse_path(path).map_err(|e| format!("--set `{path}`: {e}"))?;
    }
    let [(base, base_lit), (target, target_lit)] = files.as_slice() else {
        return Err("diff needs BASE and TARGET".into());
    };
    a.base_stdin = !base_lit && base == "-";
    a.target_stdin = !target_lit && target == "-";
    if a.base_stdin && a.target_stdin {
        return Err("stdin `-` cannot be given for both BASE and TARGET".into());
    }
    if a.stdin_filepath.is_some() && !a.base_stdin && !a.target_stdin {
        return Err("--stdin-filepath requires stdin `-`".into());
    }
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
    base_vars: usize,
    target_vars: usize,
    vectors: Vec<RunOpts>,
    target_vectors: Vec<RunOpts>,
    energy_runs: usize,
    params: String,
    proof: Option<(Proofs, Proofs)>,
}

fn compile_side(
    a: &Args,
    i: &Input,
    cache: &mut DiffCache,
) -> Result<(stages::CompiledNative, Vec<Run>), Exit> {
    let need_layout = !a.sets.is_empty() || crate::named_runs::has_named(&i.src);
    let compiled = if i.is_materialized() {
        stages::compile_native_with_manifest(
            &i.display,
            &i.parse_path,
            &i.src,
            a.opt,
            need_layout,
            i.manifest.clone(),
        )?
    } else {
        let compiled = stages::compile_native_cached(
            &i.display,
            &i.parse_path,
            &i.src,
            a.opt,
            need_layout,
            i.manifest.clone(),
            &cache.manifests,
            &cache.bad_manifests,
            &|p| cache.read_import(p),
        )?;
        cache.record_snapshot(&compiled.imports);
        compiled
    };
    let memory = compiled.module.declared_memory(&compiled.arrays);
    let runs = crate::named_runs::runs_prepared(&i.src, &compiled.module, compiled.layout.as_ref())
        .and_then(|rs| {
            (rs.iter())
                .map(|r| r.filled(&compiled.module.vars, memory))
                .collect()
        })
        .map_err(|e| fail(Exit::Diagnostics, format!("{}: {e}", i.display)))?;
    Ok((compiled, runs))
}

fn read_stdin(display: &str) -> Result<String, Exit> {
    std::io::read_to_string(std::io::stdin().lock()).map_err(|e| {
        let label = if display == "-" {
            "stdin".to_owned()
        } else {
            format!("{display} (stdin)")
        };
        fail(Exit::Io, format!("{label}: {e}"))
    })
}

fn explicit(a: &Args, store: Option<Vec<u32>>) -> RunOpts {
    RunOpts {
        store,
        fuel: a.fuel.unwrap_or(recant_ast::runs::DEFAULT_FUEL),
        budget: a.budget.unwrap_or(recant_ast::runs::DEFAULT_BUDGET),
        steps: a.steps.unwrap_or(recant_emu::step::DEFAULT_STEPS),
        engine: Engine::Mir,
        backward: false,
    }
}

fn vectors(a: &Args, left: &[Run], right: &[Run]) -> Vec<RunOpts> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in left.iter().chain(right) {
        let fuel = a.fuel.unwrap_or(r.fuel);
        let budget = a.budget.unwrap_or(r.budget);
        if seen.insert((r.start.clone(), fuel, budget)) {
            out.push(RunOpts {
                store: Some(r.start.clone()),
                fuel,
                budget,
                steps: a.steps.unwrap_or(recant_emu::step::DEFAULT_STEPS),
                engine: Engine::Mir,
                backward: false,
            });
        }
    }
    out
}

fn proofs(c: &Contracted, src: &str, lines: &[Run]) -> Result<Proofs, Exit> {
    let p = prove_contracted(c, src, lines);
    if let Some(error) = &p.error {
        return Err(fail(Exit::Diagnostics, format!("--prove: {error}")));
    }
    Ok(p)
}

fn starts(
    a: &Args,
    (base, bc, bl): (&Input, &stages::CompiledNative, &[Run]),
    (target, tc, tl): (&Input, &stages::CompiledNative, &[Run]),
) -> Result<(Vec<RunOpts>, Vec<RunOpts>), Exit> {
    let (bm, tm) = (&bc.module, &tc.module);
    if let Some(words) = &a.store {
        let side = |name: &str, spec: &str, c: &stages::CompiledNative| {
            let (m, hint) = (&c.module, crate::args::HINT);
            match recant_ast::runs::filled(words, &m.vars, m.declared_memory(&c.arrays)) {
                Err(e) => Err(fail(
                    Exit::Usage,
                    format!("--store on {name} {spec} {e} {hint}"),
                )),
                Ok(s) if s.len() > m.vars.len() && !m.uses_memory() => Err(fail(
                    Exit::Usage,
                    format!(
                        "--store on {name} {spec} has {}; the program has {} ({}) and no data memory {hint}",
                        recant_ast::runs::count(s.len(), "word"),
                        recant_ast::runs::count(m.vars.len(), "variable"),
                        m.vars.join(" ")
                    ),
                )),
                Ok(s) => Ok(vec![explicit(a, Some(s))]),
            }
        };
        return Ok((
            side("BASE", a.base_display(), bc)?,
            side("TARGET", a.target_display(), tc)?,
        ));
    }
    if !a.sets.is_empty() || (bl.is_empty() && tl.is_empty()) {
        let opts = explicit(a, None);
        let side = |name: &str, spec: &str, i: &Input, c: &stages::CompiledNative| {
            let on = format!("on {name} {spec}: ");
            crate::named_store::resolve_prepared_on(
                &on,
                &i.display,
                &i.src,
                &c.module,
                &a.sets,
                &opts,
                &c.arrays,
                c.layout.as_ref(),
                &|p| c.imports.read(p),
            )
        };
        let b = side("BASE", a.base_display(), base, bc)?;
        return Ok((
            vec![b],
            vec![side("TARGET", a.target_display(), target, tc)?],
        ));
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
    let memory = |c: &stages::CompiledNative| c.module.declared_memory(&c.arrays);
    let (base_mem, target_mem) = (memory(bc), memory(tc));
    if base_mem != target_mem
        && bl
            .iter()
            .chain(tl)
            .any(|r| r.start.len().saturating_sub(bm.vars.len()) < base_mem.max(target_mem))
    {
        return Err(fail(
            Exit::Usage,
            format!(
                "cannot share // run: vectors across mismatched declared memory widths ({base_mem} vs {target_mem} words)"
            ),
        ));
    }
    let v = vectors(a, bl, tl);
    Ok((v.clone(), v))
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let is_stdin = a.base_stdin || a.target_stdin;
    let (stdin_manifest, preloaded_params) = if is_stdin {
        let stdin_name = a.stdin_filepath.as_deref().unwrap_or("-");
        let manifest = crate::project::configuration(stdin_name)?;
        let params = crate::profile_energy::params(&EnergyOpts {
            params: a.params.clone(),
            cmos_ops: None,
            cmos_rv32: None,
        })?;
        (manifest, Some(params))
    } else {
        (None, None)
    };
    let mut cache = DiffCache::default();
    cache.record_manifest(stdin_manifest.as_ref());
    let (base, target) = match (a.base_stdin, a.target_stdin) {
        (true, false) => {
            let target = Input::load_cached(&a.target, &mut cache)?;
            let src = read_stdin(a.base_display())?;
            let base = Input::from_stdin(
                a.base_display(),
                a.stdin_filepath.is_none(),
                src,
                stdin_manifest,
            );
            (base, target)
        }
        (false, true) => {
            let base = Input::load_cached(&a.base, &mut cache)?;
            let src = read_stdin(a.target_display())?;
            let target = Input::from_stdin(
                a.target_display(),
                a.stdin_filepath.is_none(),
                src,
                stdin_manifest,
            );
            (base, target)
        }
        (false, false) => (
            Input::load_cached(&a.base, &mut cache)?,
            Input::load_cached(&a.target, &mut cache)?,
        ),
        (true, true) => unreachable!("parse rejects stdin for both sides"),
    };
    let (bc, bl) = compile_side(a, &base, &mut cache)?;
    let (tc, tl) = compile_side(a, &target, &mut cache)?;
    if a.zero_burn {
        crate::zero_burn_gate::refuse(a.target_display(), &tc.module)?;
    }
    let (vectors, target_vectors) = starts(a, (&base, &bc, &bl), (&target, &tc, &tl))?;
    let (params, pfile) = match preloaded_params {
        Some(loaded) => loaded,
        None => crate::profile_energy::params(&EnergyOpts {
            params: a.params.clone(),
            cmos_ops: None,
            cmos_rv32: None,
        })?,
    };
    let proof = if a.prove {
        Some((
            proofs(&bc.contracted, &base.src, &bl)?,
            proofs(&tc.contracted, &target.src, &tl)?,
        ))
    } else {
        None
    };
    let (base_side, br) = measure::measure(&base, &bc, &vectors, a.opt)?;
    let (target_side, tr) = measure::measure(&target, &tc, &target_vectors, a.opt)?;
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
        base: base_side,
        target: target_side,
        base_vars: bc.module.vars.len(),
        target_vars: tc.module.vars.len(),
        energy_runs: eligible.iter().filter(|&&v| v).count(),
        vectors,
        target_vectors,
        params: pfile,
        proof,
    };
    measure::dynamic(&mut report.base, &br, &eligible, &params)?;
    measure::dynamic(&mut report.target, &tr, &eligible, &params)?;
    let verdict = a
        .fail_on_regression
        .then(|| gate::check(&report, a.max_regression_pct.map_or(0.0, |Pct(p)| p)));
    stages::say(&if a.json {
        render::json(a, &report, verdict.as_ref())
    } else {
        render::table(a, &report, verdict.as_ref())
    })?;
    Ok(if verdict.is_some_and(|v| !v.passed) {
        Exit::Diagnostics
    } else {
        Exit::Ok
    })
}

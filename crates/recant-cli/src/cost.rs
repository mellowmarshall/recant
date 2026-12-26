//! `recant cost` (#390, slice 1 of #24): each procedure's worst-case event
//! counts, inferred from the R-MIR with no run (`recant_mir::cost` states
//! the classes and the inference), each statement's events as R-NRG-001
//! notes (the blame, [`crate::energy_notes`] states the JSON object), and
//! the entry-point budgets' refusals ([`crate::energy_budget`]), with the
//! program's own `#[budget(...)]` limits ([`crate::source_budget`]).
//!
//! **Attojoules only here, in the report.** Each worst case is priced by
//! the recant-energy parameter set (`--params`, default the stage-2 set)
//! and labelled by it (`recant_energy::label`: CALIBRATED where the
//! simulation gate, #23, is closed at the set's pick, else UNCALIBRATED);
//! the report's one label is [`report_label`]'s, over the procedures it
//! shows, so it names every class any figure shown prices. The counts map to the set's classes: `data` to
//! `forward` (the set prices `uncompute` the same), `erased_bits / 32`
//! to `burn`, `parks` to `park`, `memory`, `control` and `io` to theirs
//! ([`set_counts`]);
//! `fanouts` has no class and no price (#417; crates/recant-mir/src/cost.rs
//! states why no price per fanout can hold).
//! recant-energy gives each figure
//! in units of E_CMOS; one E_CMOS is Baseline A's energy per RV32
//! instruction, from its lowest to its highest workload
//! (`data/baseline_a.tsv`, the set's own source). Each end of the aJ
//! range is the figure's end, over every η of the set, times E_CMOS's
//! same end, so the range is at least as wide as its inputs'. Nothing is
//! locked or budgeted in aJ: a recalibration moves these figures and no
//! count.
//!
//! **Under the entry contract** (#440): a lifted program whose `main` has
//! a loop with a pass count the lifter states shows `main`'s worst case
//! under the lifter's entry contract on a line of its own, beside the
//! general one (`recant_mir::cost::under`), or `none` and the reason when
//! that worst case is unbounded. Budgets read the general one.
//!
//! **The JSON form** (`--json`): `{"program", "label", "procedures":
//! [{"name", "worst": {CLASS: N, ...} | null, "unbounded": REASON | null,
//! "aj": {"lo", "hi"} | null, "contract": {CLASS: N, ...} | null,
//! "contract_unbounded": REASON | null}],
//! "diagnostics": [NOTE, ...]}`; [`crate::cost_render`] writes each form.
//!
//! **v2 flags** (#1482): `--opt` costs the R-MIR recant-opt gives (sites
//! then name R-MIR places, and a lifted program has no entry-contract
//! count); `--proc NAME` shows one procedure, every budget still checked;
//! `--summary` leaves out the R-NRG-001 notes; `--zero-burn` adds the
//! budget `erased_bits<=0` to each procedure shown.

use crate::args_cost::CostCmd;
use crate::cost_render::{Report, Row, render};
use crate::energy_budget::{self, Budget};
use crate::energy_notes::{Note, blame};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::profile::{CLASSES, Class};
use crate::stages::{self, fail};
use recant_ast::diag::Code;
use recant_energy::{Params, Range, Reference, WORD_BITS, estimate, label};
use recant_mir::cost::Events;
use recant_mir::lower::SourceMap;
use std::path::{Path, PathBuf};

/// The counts of `e` by the parameter set's classes, the classes of
/// `recant profile` (module doc).
pub fn set_counts(e: &Events) -> Vec<(&'static str, u64)> {
    let [data, bits, _, parks, memory, control, io] = e.0;
    let count = |c: Class| match c {
        Class::Forward => data,
        Class::Uncompute => 0,
        Class::Burn => bits / WORD_BITS,
        Class::Park => parks,
        Class::Memory => memory,
        Class::Control => control,
        Class::Io => io,
    };
    CLASSES.iter().map(|(c, n)| (*n, count(*c))).collect()
}

/// The aJ range of `e` under `p`, and the figure's label.
pub fn priced(p: &Params, e: &Events) -> Result<(Range, String), String> {
    let counts = set_counts(e);
    let est = estimate(p, &counts, "forward", Some((1, Reference::Given)))?;
    let lo = est
        .at
        .iter()
        .map(|a| a.ratio.lo)
        .fold(f64::INFINITY, f64::min);
    let hi = est.at.iter().map(|a| a.ratio.hi).fold(0.0, f64::max);
    let t = recant_energy::measured::Table::parse(recant_energy::BASELINE_A_TSV, "workload")?;
    let (pj_lo, pj_hi) = recant_energy::calibrate::span(&t, "pj_per_instr", &[])?;
    let aj = Range {
        lo: lo * pj_lo * 1e6,
        hi: hi * pj_hi * 1e6,
    };
    Ok((aj, label(p, &est)))
}

/// The one label of a report of the figures `es` under `p`: the label of
/// the most events of each class over them, so it names every class any
/// of them prices; `None` with no figure.
pub fn report_label<'a>(
    p: &Params,
    es: impl IntoIterator<Item = &'a Events>,
) -> Result<Option<String>, String> {
    let most = es.into_iter().fold(None, |m: Option<Events>, e| {
        Some(m.unwrap_or_default().max(*e))
    });
    most.map(|e| priced(p, &e).map(|(_, l)| l)).transpose()
}

/// The program `file` (`lift`: a function of LLVM IR `file`), with its
/// id from its repository root (`energy_budget::locate`), and that root;
/// with `opt`, its R-MIR optimized (`crate::certify::optimized`). An
/// optimized native program keeps its source (its in-source budgets) and
/// no map, so each site is its R-MIR place.
pub fn costed(
    file: &str,
    lift: Option<&str>,
    opt: bool,
) -> Result<(Costed, Option<PathBuf>), Exit> {
    costed_src(file, stages::read(file)?, lift, opt)
}

/// [`costed`] for the text `src` named `file`, which need not be on disk
/// (standard input): `file` names it in the output, and its directory
/// resolves its imports and finds its repository root.
pub fn costed_src(
    file: &str,
    src: String,
    lift: Option<&str>,
    opt: bool,
) -> Result<(Costed, Option<PathBuf>), Exit> {
    let manifest = crate::project::for_file(file).ok();
    let where_at =
        located_path_with_manifest(file, false, manifest.as_ref().and_then(Option::as_ref));
    let (c, root, _) = costed_prepared(file, src, lift, opt, where_at, manifest)?;
    Ok((c, root))
}

fn costed_prepared(
    file: &str,
    src: String,
    lift: Option<&str>,
    opt: bool,
    (id, root): (String, Option<PathBuf>),
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
) -> Result<
    (
        Costed,
        Option<PathBuf>,
        Option<recant_ast::contracts::Contracted>,
    ),
    Exit,
> {
    let Some(func) = lift else {
        let compiled = stages::compile_native_with_manifest(
            file,
            Path::new(file),
            &src,
            opt,
            false,
            manifest,
        )?;
        let map = match opt {
            true => SourceMap {
                main: Vec::new(),
                procs: Vec::new(),
            },
            false => compiled.map,
        };
        return Ok((
            Costed::new(id, compiled.module, Some((src, map))),
            root,
            Some(compiled.contracted),
        ));
    };
    let l = recant_lift::lift(&src, func)
        .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
    let id = format!("{id}@{func}");
    if !opt {
        return Ok((Costed::lifted(id, l), root, None));
    }
    let m = l.memory.map_or(l.module, |w| w.module);
    Ok((
        Costed::new(id, crate::certify::optimized(&m), None),
        root,
        None,
    ))
}

#[doc = "The id and repository root of `file`, reusing a pre-validated optional manifest without re-opening `recant.toml`."]
pub(crate) fn located_path_with_manifest(
    file: &str,
    unnamed_stdin: bool,
    manifest: Option<&recant_syntax::manifest::Manifest>,
) -> (String, Option<PathBuf>) {
    if unnamed_stdin {
        if let Ok(cwd) = std::env::current_dir() {
            let dir = std::fs::canonicalize(&cwd).unwrap_or(cwd);
            let virtual_abs = dir.join(file);
            let root = manifest
                .map(recant_syntax::manifest::Manifest::root)
                .or_else(|| {
                    virtual_abs
                        .ancestors()
                        .skip(1)
                        .find(|d| d.join(energy_budget::PATH).is_file())
                });
            if let Some(r) = root {
                let rel = virtual_abs.strip_prefix(r).unwrap_or(&virtual_abs);
                return (
                    rel.to_string_lossy().replace('\\', "/"),
                    Some(r.to_path_buf()),
                );
            }
        }
        return (file.to_owned(), None);
    }
    let path = Path::new(".").join(file);
    if !path.exists()
        && let Some(resolved) = crate::doc_cache::resolve_virtual_path(file)
    {
        let anchored = energy_budget::locate_with_manifest(&resolved.to_string_lossy(), manifest);
        if anchored.1.is_some() {
            return anchored;
        }
    }
    energy_budget::locate_with_manifest(file, manifest)
}

pub(crate) fn budgets_with_warnings(
    path: Option<&str>,
    root: Option<&Path>,
) -> Result<(Vec<Budget>, Vec<String>), Exit> {
    let default = root.map(|r| r.join(energy_budget::PATH).to_string_lossy().into_owned());
    let Some(file) = path.map(String::from).or(default) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let bs = energy_budget::read(&file, path.is_some()).map_err(|e| fail(Exit::Usage, e))?;
    let mut warnings = Vec::new();
    if let Some(r) = root {
        for b in energy_budget::unmatched(&bs, r) {
            warnings.push(format!(
                "recant: {}:{}: warning: no program `{}` under {}: this budget checks nothing",
                b.file,
                b.line,
                b.program,
                r.display()
            ));
        }
    }
    Ok((bs, warnings))
}

/// The budgets: `--budgets FILE` (which must exist), else
/// [`energy_budget::PATH`] at the program's repository root, if there is
/// one. A budget that names no program under the root is warned of.
pub fn budgets(path: Option<&str>, root: Option<&Path>) -> Result<Vec<Budget>, Exit> {
    let (bs, warnings) = budgets_with_warnings(path, root)?;
    for w in warnings {
        warn!("{w}");
    }
    Ok(bs)
}

/// The budget refusals of `c`, said on stderr; `Exit::Diagnostics` when
/// there is one (`recant build` stops there).
pub fn refused(c: &Costed, budgets: &[Budget]) -> Result<Vec<Note>, Exit> {
    energy_budget::check(c, budgets).map_err(|e| fail(Exit::Usage, e))
}

/// The budgets of `c`, the program `file`: [`budgets`], then its
/// in-source ones ([`crate::source_budget::read`]).
pub fn with_source(
    file: &str,
    c: &Costed,
    path: Option<&str>,
    root: Option<&Path>,
) -> Result<Vec<Budget>, Exit> {
    let manifest = crate::project::configuration(file)?;
    with_source_prepared(file, c, None, path, root, manifest.as_ref())
}

fn with_source_prepared(
    file: &str,
    c: &Costed,
    contracted: Option<&recant_ast::contracts::Contracted>,
    path: Option<&str>,
    root: Option<&Path>,
    manifest: Option<&recant_syntax::manifest::Manifest>,
) -> Result<Vec<Budget>, Exit> {
    let path = crate::project::defaults(manifest, path.map(String::from), |m| {
        m.energy.budgets.as_ref()
    })
    .map_err(|e| fail(Exit::Usage, e))?;
    let mut bs = budgets(path.as_deref(), root)?;
    if let Some(k) = contracted {
        if let Some((src, _)) = c.source.as_ref() {
            bs.extend(crate::source_budget::read_contracted(file, src, k, c));
        }
    } else if c.source.is_some() {
        bs.extend(crate::source_budget::read(file, c));
    }
    Ok(bs)
}

/// `recant build`'s budget gate for the native program `file`.
pub fn gate(file: &str, budgets_file: Option<&str>) -> Result<(), Exit> {
    let src = stages::read(file)?;
    let manifest = crate::project::for_file(file).ok();
    let where_at =
        located_path_with_manifest(file, false, manifest.as_ref().and_then(Option::as_ref));
    let prepared = costed_prepared(file, src, None, false, where_at, manifest.clone())?;
    gated_prepared(file, prepared, budgets_file, manifest)
}

/// [`gate`] for standard input's text `src`, named `file`, which is never
/// opened: with `named_stdin` (`--stdin-filepath`) its directory finds its
/// repository root, else its id is `-` and it has no root.
pub fn gate_src(
    file: &str,
    src: String,
    named_stdin: bool,
    budgets_file: Option<&str>,
) -> Result<(), Exit> {
    let manifest = crate::project::for_file(file).ok();
    let where_at = if named_stdin {
        located_path_with_manifest(file, false, manifest.as_ref().and_then(Option::as_ref))
    } else {
        ("-".to_owned(), None)
    };
    let prepared = costed_prepared(file, src, None, false, where_at, manifest.clone())?;
    gated_prepared(file, prepared, budgets_file, manifest)
}

fn gated_prepared(
    file: &str,
    (c, root, contracted): (
        Costed,
        Option<PathBuf>,
        Option<recant_ast::contracts::Contracted>,
    ),
    budgets_file: Option<&str>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
) -> Result<(), Exit> {
    let manifest = match manifest {
        Some(m) => m,
        None => crate::project::configuration(file)?,
    };
    let bs = with_source_prepared(
        file,
        &c,
        contracted.as_ref(),
        budgets_file,
        root.as_deref(),
        manifest.as_ref(),
    )?;
    let notes = refused(&c, &bs)?;
    for n in &notes {
        warn!("{}", n.human());
    }
    match notes.is_empty() {
        true => Ok(()),
        false => Err(Exit::Diagnostics),
    }
}

/// The `--zero-burn` budget of procedure `proc` of `c`: no erased bit.
fn zero_burn(c: &Costed, proc: &str) -> Budget {
    let erased = recant_mir::cost::class("erased_bits").expect("erased_bits is a class");
    Budget {
        program: c.id.clone(),
        proc: proc.to_string(),
        limits: vec![(erased, 0)],
        file: "--zero-burn".into(),
        line: 0,
    }
}

/// `recant cost`.
pub fn command(a: &CostCmd, params: &Params) -> Result<Exit, Exit> {
    command_with_manifest(a, params, None)
}

pub(crate) fn command_with_manifest(
    a: &CostCmd,
    params: &Params,
    pre_manifest: Option<Option<recant_syntax::manifest::Manifest>>,
) -> Result<Exit, Exit> {
    let name = a.path();
    let src = if a.stdin {
        crate::check_gate::read_stdin()?
    } else {
        stages::read(&a.file)?
    };
    let manifest_res = match pre_manifest {
        Some(m) => Ok(m),
        None => crate::project::for_file(name),
    };
    let manifest_opt = manifest_res.as_ref().ok().and_then(Option::as_ref);
    let where_at = if a.stdin {
        if a.stdin_filepath.is_some() {
            located_path_with_manifest(name, false, manifest_opt)
        } else {
            ("-".to_owned(), None)
        }
    } else {
        energy_budget::locate_with_manifest(&a.file, manifest_opt)
    };
    let (c, root, contracted) = match (a.lift.as_deref(), &manifest_res) {
        (None, Err(e)) => {
            stages::report(
                name,
                &[recant_ast::diag::Diagnostic::new(
                    Code::Import,
                    recant_ast::span::Span::default(),
                    e.clone(),
                )],
                &src,
            );
            return Err(Exit::Diagnostics);
        }
        (lift, res) => {
            costed_prepared(name, src, lift, a.opt, where_at, res.as_ref().ok().cloned())?
        }
    };
    let names: Vec<&str> = c.procs().map(|(_, n)| n).collect();
    if let Some(p) = a.proc.as_deref()
        && !names.contains(&p)
    {
        let msg = format!(
            "{}: no procedure `{p}`; available: {}",
            c.id,
            names.join(", ")
        );
        return Err(fail(Exit::Usage, msg));
    }
    let manifest = manifest_res.map_err(|e| fail(Exit::Diagnostics, e))?;
    let picked = |n: &str| a.proc.as_deref().is_none_or(|p| p == n);
    let mut bs = with_source_prepared(
        name,
        &c,
        contracted.as_ref(),
        a.budgets.as_deref(),
        root.as_deref(),
        manifest.as_ref(),
    )?;
    if a.zero_burn {
        bs.extend(names.iter().filter(|n| picked(n)).map(|n| zero_burn(&c, n)));
    }
    let refusals: Vec<Note> = refused(&c, &bs)?
        .into_iter()
        .filter(|n| picked(&n.proc))
        .collect();
    let mut rows: Vec<Row> = Vec::new();
    for (p, name) in c.procs() {
        let (worst, why, aj) = match c.costs.of(p) {
            Ok(e) => {
                let (r, _) = priced(params, e).map_err(|e| fail(Exit::Usage, e))?;
                (Some(*e), None, Some(r))
            }
            Err(u) => (
                None,
                Some(format!("{}: {}", c.place(p, u.site()), u.reason(&c.module))),
                None,
            ),
        };
        if picked(name) {
            rows.push((name.to_string(), worst, why, aj, c.under_contract(p)));
        }
    }
    let shown = rows.iter().filter_map(|r| r.1.as_ref());
    let set_label = report_label(params, shown)
        .map_err(|e| fail(Exit::Usage, e))?
        .unwrap_or_default();
    let notes: Vec<Note> = blame(&c)
        .into_iter()
        .filter(|n| !(a.summary && n.code == Code::StatementEvents) && picked(&n.proc))
        .chain(refusals.iter().cloned())
        .collect();
    let report = Report {
        id: &c.id,
        label: &set_label,
        branch_words: c.module.branch_token_words(),
        rows: &rows,
        notes: &notes,
        summary: a.summary,
    };
    stages::say(&render(a.format, &report))?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(!refusals.is_empty())])
}

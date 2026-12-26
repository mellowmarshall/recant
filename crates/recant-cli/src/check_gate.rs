//! `recant check` (#973, slice 2 of #34): the diagnostics of a program, and
//! with `--prove` or `--budgets` one gate over three kinds of check: the
//! static checks (syntax, well-formedness, park flags), the proofs of its
//! contracts ([`crate::check_prove`]) and its entry-point budgets
//! ([`crate::energy_budget`]). A program with diagnostics is not proved or
//! costed. `laws_checked` are the laws (`recant_syntax::laws`) that one of
//! the passes run enforces.
//!
//! A clean program that puts a procedure under `#[deny(thermodynamic_loss)]`
//! also passes the thermodynamic-loss gate ([`crate::analyze_deny`]) on
//! each of its `// run:` lines, under the default set or `--params`: each
//! refusal is one more diagnostic (`R-NRG-004`), so a program whose
//! governed procedures pass prints what it would without the attribute.
//!
//! A clean program with a `#[budget(CLASS <= N, ...)]` procedure is judged
//! by its static worst case, with no run ([`crate::source_budget`]): each
//! procedure with no worst case is one more diagnostic (`R-NRG-002`) and
//! each class over its limit one more (`R-NRG-003`, at the statement that
//! takes it over); with a gate flag, `laws_checked` then names
//! `recant_mir::cost` and `recant_cli::energy_budget`. The `budgets`
//! object below is the budget file's alone; its one `label` is
//! [`crate::cost::report_label`]'s over its entries' worst cases.
//!
//! **The JSON form** (`--json` with `--prove` or `--budgets`): `{"ok",
//! "file", "laws_checked": [ID, ...], "diagnostics": [DIAGNOSTIC, ...],
//! "proofs": null | {"solver", "error", "contract_count", "results":
//! [{"procedure", "outcome", "detail", "fuel": [F, B] | null, "memory",
//! "clauses"}]}, "budgets": null | {"file", "program", "label", "entries":
//! [{"procedure", "limits": {CLASS: N}, "worst": {CLASS: N} | null, "aj":
//! {"lo", "hi"} | null, "ok"}], "refusals": [NOTE, ...]}}`; `proofs` and
//! `budgets` are null when not asked for or when the program has
//! diagnostics. Without either flag, `--json` is the diagnostics array
//! alone. The exit is 0 when `ok`, else 1.

use crate::analyze_deny;
use crate::args::HINT;
use crate::args_check::CheckCmd;
use crate::check_prove::{Proofs, prove_contracted, prove_contracted_explained};
use crate::check_snapshot::{self, Snapshot};
use crate::cost::{self, priced, report_label};
use crate::cost_render::counts;
use crate::energy_notes::{Note, words};
use crate::exit::Exit;
use crate::project;
use crate::sarif::OutputFormat;
use crate::source_budget;
use crate::stages;
use recant_ast::diag::{Code, Diagnostic};
use recant_energy::Range;
use recant_mir::cost::{CLASSES, Events};
use recant_syntax::attrs::DENY_LOSS;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::laws::{
    BY_BUDGET, BY_CHECK, BY_COST, BY_DENY, BY_EDITION, BY_PARK, BY_SPEC, checked_by,
};
use recant_syntax::manifest::Manifest;
use recant_syntax::render::string;
use std::borrow::Cow;

/// One budgeted entry point's verdict.
pub(crate) struct Entry {
    pub(crate) procedure: String,
    limits: Vec<(usize, u64)>,
    pub(crate) worst: Option<Events>,
    aj: Option<Range>,
    pub(crate) ok: bool,
    /// From the program's own `#[budget(...)]`, not the budget file.
    pub(crate) source: bool,
}

/// The budget verdict of a program.
pub(crate) struct Budgets {
    pub(crate) file: String,
    pub(crate) program: String,
    pub(crate) label: Option<String>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) refusals: Vec<Note>,
    pub(crate) warnings: Vec<String>,
    pub(crate) unmatched: bool,
}

pub(crate) struct Diagnosed {
    pub(crate) ds: Vec<Diagnostic>,
    pub(crate) library: bool,
    stub: Option<&'static str>,
    unnamed_stdin: bool,
    denied: bool,
    pub(crate) budgets: Option<String>,
    pub(crate) params: Option<String>,
    pub(crate) in_source: bool,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) imports: ImportSnapshot,
    pub(crate) mir_us: u64,
    snapshot: Option<Snapshot>,
}

impl Diagnosed {
    pub(crate) fn gated(&self, c: &CheckCmd) -> bool {
        (c.prove && !c.fast) || self.budgets.is_some()
    }

    fn effective<'a>(&self, src: &'a str) -> Cow<'a, str> {
        match self.stub {
            Some(s) if self.library => Cow::Owned(format!("{src}{s}")),
            _ => Cow::Borrowed(src),
        }
    }
}

pub(crate) struct Gate {
    pub(crate) ok: bool,
    pub(crate) laws: Vec<&'static str>,
    pub(crate) proofs: Option<Proofs>,
    pub(crate) budgets: Option<Budgets>,
    pub(crate) warnings: Vec<String>,
}

/// `recant check`.
pub fn command(c: &CheckCmd) -> Result<Exit, Exit> {
    if c.explain && !c.prove {
        return Err(stages::fail(
            Exit::Usage,
            format!("`--explain` needs `--prove` {HINT}"),
        ));
    }
    let input = match c.files.as_slice() {
        [] if c.stdin => check_snapshot::Input::read_stdin(
            c.stdin_filepath.as_deref().unwrap_or("-"),
            c.stdin_filepath.is_none(),
        )?,
        [one] if !c.stdin && !check_snapshot::Input::names_dir(one) => {
            check_snapshot::Input::read_file(one)?
        }
        _ => return crate::check_batch::command(c),
    };
    crate::inc_store_check::run_single(c, &input)
}

#[doc = "The source on standard input."]
pub(crate) fn read_stdin() -> Result<String, Exit> {
    std::io::read_to_string(std::io::stdin().lock())
        .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))
}

pub(crate) fn diagnose_input(
    c: &CheckCmd,
    input: &check_snapshot::Input,
) -> Result<Diagnosed, Exit> {
    let mut cache = crate::check_batch::CheckCache::default();
    diagnose_input_cached(c, input, &mut cache)
}

pub(crate) fn diagnose_input_cached(
    c: &CheckCmd,
    input: &check_snapshot::Input,
    cache: &mut crate::check_batch::CheckCache,
) -> Result<Diagnosed, Exit> {
    let file = input.display.as_str();
    let src = input.src.as_str();
    let stdin = input.stdin;
    let mut prepared = check_snapshot::prepare_cached(c, input, cache)?;
    let clean = prepared.snapshot.is_some();
    let budgets = project::defaults(prepared.manifest.as_ref(), c.budgets.clone(), |m| {
        m.energy.budgets.as_ref()
    })
    .map_err(|e| stages::fail(Exit::Usage, e))?;
    let params = project::defaults(prepared.manifest.as_ref(), c.params.clone(), |m| {
        m.energy.params.as_ref()
    })
    .map_err(|e| stages::fail(Exit::Usage, e))?;
    let denied = prepared
        .snapshot
        .as_ref()
        .map_or_else(analyze_deny::Denied::default, Snapshot::denied);
    if clean && denied.names.is_empty() && c.params.is_some() && budgets.is_none() {
        let why = format!("`--params` is for --budgets or a program with {DENY_LOSS} {HINT}");
        return Err(stages::fail(Exit::Usage, why));
    }
    if !denied.names.is_empty() && !c.fast {
        let unmeasured = match (prepared.library, stdin) {
            (true, _) => Some(
                "requires a `main` entry point to measure (not verifiable in `--library` mode)",
            ),
            (false, true) => Some(
                "is measured from a file on disk (not verifiable from stdin; check it by path)",
            ),
            (false, false) => None,
        };
        if let Some(why) = unmeasured {
            for name in &denied.names {
                if name.span.end <= src.len() {
                    prepared.ds.push(Diagnostic {
                        code: Code::ThermodynamicLoss,
                        span: name.span,
                        message: format!("{DENY_LOSS} on `{}` {why}", name.text),
                        expected: Vec::new(),
                    });
                }
            }
        } else if let Some(snap) = prepared.snapshot.as_mut() {
            prepared
                .ds
                .extend(snap.run_deny(file, src, &denied, params.as_deref())?);
        }
    }
    let mut d = Diagnosed {
        ds: prepared.ds,
        library: prepared.library,
        stub: prepared.stub,
        unnamed_stdin: input.unnamed_stdin,
        denied: !denied.names.is_empty() && !c.fast,
        budgets,
        params,
        in_source: prepared
            .snapshot
            .as_ref()
            .is_some_and(|snap| !snap.contracted.budgets.is_empty()),
        manifest: prepared.manifest,
        imports: prepared.imports,
        mir_us: prepared.mir_us,
        snapshot: prepared.snapshot,
    };
    let effective = d.effective(src);
    if d.in_source
        && let Some(snap) = d.snapshot.as_mut()
    {
        d.ds.extend(snap.run_source_budgets(file, src, &effective, d.unnamed_stdin)?);
    }
    if c.zero_burn
        && let Some(snap) = &d.snapshot
    {
        d.ds.extend(crate::zero_burn::diagnostics(
            src,
            &effective,
            &snap.module,
            &snap.map,
            &snap.contracted.origins,
        ));
    }
    Ok(d)
}

pub(crate) fn gate(c: &CheckCmd, file: &str, src: &str, d: &Diagnosed) -> Result<Gate, Exit> {
    let effective = d.effective(src);
    let proofs = match (c.prove && !c.fast, &d.snapshot) {
        (true, Some(snap)) => {
            let lines = snap.proof_runs(file, &effective)?;
            let prove = if c.explain {
                prove_contracted_explained
            } else {
                prove_contracted
            };
            Some(prove(&snap.contracted, &effective, &lines))
        }
        _ => None,
    };
    let budgets = match (&d.budgets, &d.snapshot) {
        (Some(f), Some(snap)) => Some(snap.with_costed_and_params(
            file,
            &effective,
            d.unnamed_stdin,
            d.params.as_deref(),
            |costed, root, energy_params| {
                let (bs, mut unmatched_warnings) = cost::budgets_with_warnings(Some(f), root)?;
                let has_unmatched = !unmatched_warnings.is_empty();
                let mut out = budgeted_eval(
                    file,
                    costed,
                    d.library && d.stub.is_some(),
                    f,
                    bs,
                    energy_params,
                    false,
                    None,
                )?;
                unmatched_warnings.append(&mut out.warnings);
                out.warnings = unmatched_warnings;
                out.unmatched = has_unmatched;
                Ok(out)
            },
        )?),
        _ => None,
    };
    let ok = d.ds.is_empty()
        && proofs.as_ref().is_none_or(Proofs::ok)
        && budgets.as_ref().is_none_or(|b| b.refusals.is_empty());
    let mut passes = vec![BY_CHECK, BY_PARK, BY_EDITION];
    if d.denied {
        passes.push(BY_DENY);
    }
    if proofs.is_some() {
        passes.push(BY_SPEC);
    }
    if budgets.is_some() || d.in_source {
        passes.extend([BY_COST, BY_BUDGET]);
    }
    let mut warnings = budgets
        .as_ref()
        .map_or_else(Vec::new, |b| b.warnings.clone());
    if c.format != OutputFormat::Sarif
        && let Some(e) = proofs.as_ref().and_then(|p| p.error.as_ref())
    {
        warnings.push(format!("recant: {file}: --prove: {e}"));
    }
    Ok(Gate {
        ok,
        laws: checked_by(&passes),
        proofs,
        budgets,
        warnings,
    })
}

pub(crate) fn proofs_json(c: &CheckCmd, g: &Gate) -> String {
    (g.proofs.as_ref()).map_or("null".to_string(), |p| p.json_explained(c.explain))
}

#[doc = "The budget verdict of an already-located, parsed, and lowered native program without re-opening `recant.toml`."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn budgeted_prepared_located(
    file: &str,
    id: String,
    root: Option<std::path::PathBuf>,
    virtual_id: Option<&str>,
    src: &str,
    contracted: &recant_ast::contracts::Contracted,
    m: recant_mir::ir::Module,
    map: recant_mir::lower::SourceMap,
    budgets: &str,
    bs: Vec<crate::energy_budget::Budget>,
    params: &recant_energy::Params,
    in_source: bool,
) -> Result<Budgets, Exit> {
    let mut has_unmatched = false;
    if let Some(r) = root.as_deref() {
        let others: Vec<_> = bs
            .iter()
            .filter(|b| b.program != id && virtual_id != Some(b.program.as_str()))
            .cloned()
            .collect();
        for b in crate::energy_budget::unmatched(&others, r) {
            has_unmatched = true;
            warn!(
                "recant: {}:{}: warning: no program `{}` under {}: this budget checks nothing",
                b.file,
                b.line,
                b.program,
                r.display()
            );
        }
    }
    let c = crate::energy_programs::Costed::new(id, m, Some((src.to_owned(), map)));
    let mut out = budgeted_eval(
        file,
        &c,
        false,
        budgets,
        bs,
        params,
        in_source,
        Some((src, contracted)),
    )?;
    out.unmatched = has_unmatched;
    for w in &out.warnings {
        warn!("{w}");
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn budgeted_eval(
    file: &str,
    c: &crate::energy_programs::Costed,
    stubbed: bool,
    budgets: &str,
    mut bs: Vec<crate::energy_budget::Budget>,
    params: &recant_energy::Params,
    in_source: bool,
    prepared: Option<(&str, &recant_ast::contracts::Contracted)>,
) -> Result<Budgets, Exit> {
    if stubbed && let Some(b) = bs.iter().find(|b| b.program == c.id && b.proc == "main") {
        return Err(stages::fail(
            Exit::Usage,
            format!("{}:{}: {} has no procedure `main`", b.file, b.line, c.id),
        ));
    }
    let from_file = bs.len();
    if in_source {
        match prepared {
            Some((src, k)) => bs.extend(source_budget::read_contracted(file, src, k, c)),
            None => bs.extend(source_budget::read(file, c)),
        }
    }
    let refusals = cost::refused(c, &bs)?;
    let mut out = Budgets {
        file: budgets.to_string(),
        program: c.id.clone(),
        label: None,
        entries: Vec::new(),
        refusals,
        warnings: Vec::new(),
        unmatched: false,
    };
    for (i, b) in bs.iter().enumerate().filter(|(_, b)| b.program == c.id) {
        let Some((p, _)) = c.procs().find(|(_, n)| *n == b.proc) else {
            continue;
        };
        let worst = c.costs.of(p).as_ref().ok().copied();
        let aj = match &worst {
            Some(e) => Some(
                priced(params, e)
                    .map_err(|e| stages::fail(Exit::Usage, e))?
                    .0,
            ),
            None => None,
        };
        let ok = worst.is_some_and(|w| b.limits.iter().all(|&(k, limit)| w.0[k] <= limit));
        out.entries.push(Entry {
            procedure: b.proc.clone(),
            limits: b.limits.clone(),
            worst,
            aj,
            ok,
            source: i >= from_file,
        });
    }
    let shown = out.entries.iter().filter_map(|e| e.worst.as_ref());
    out.label = report_label(params, shown).map_err(|e| stages::fail(Exit::Usage, e))?;
    if out.entries.iter().all(|e| e.source) {
        out.warnings.push(format!(
            "recant: {budgets}: no budget names `{}`: no entry point is checked",
            c.id
        ));
    }
    Ok(out)
}

/// The budget verdict as one JSON object (the module documentation's
/// `budgets`).
pub(crate) fn budgets_json(b: &Budgets) -> String {
    let entries: Vec<String> = (b.entries.iter())
        .map(|e| {
            let limits: Vec<String> = (e.limits.iter())
                .map(|(k, n)| format!("{}:{n}", string(CLASSES[*k])))
                .collect();
            let worst = e.worst.as_ref().map_or("null".to_string(), counts);
            let aj = e.aj.map_or("null".to_string(), |r| {
                format!("{{\"lo\":{:e},\"hi\":{:e}}}", r.lo, r.hi)
            });
            format!(
                "{{\"procedure\":{},\"limits\":{{{}}},\"worst\":{worst},\"aj\":{aj},\"ok\":{}}}",
                string(&e.procedure),
                limits.join(","),
                e.ok
            )
        })
        .collect();
    let refusals: Vec<String> = b.refusals.iter().map(Note::json).collect();
    format!(
        "{{\"file\":{},\"program\":{},\"label\":{},\"entries\":[{}],\"refusals\":[{}]}}",
        string(&b.file),
        string(&b.program),
        b.label.as_deref().map_or("null".to_string(), string),
        entries.join(","),
        refusals.join(",")
    )
}

pub(crate) fn human(file: &str, g: &Gate) -> String {
    let mut o = String::new();
    if let Some(p) = &g.proofs {
        let solver = p.solver.as_deref().unwrap_or("no solver");
        o += &format!("{file}: prove: {solver}: contracts: {}\n", p.contract_count);
        for r in &p.results {
            o += &format!("  {}\n", r.human());
            if let Some(example) = &r.counterexample {
                o += &example.human();
            }
        }
    }
    if let Some(b) = &g.budgets {
        let label = b.label.as_deref().unwrap_or("no entry point priced");
        o += &format!("{file}: budgets: {} (aJ {label})\n", b.file);
        for e in &b.entries {
            let verdict = ["over its budget", "within its budget"][usize::from(e.ok)];
            let worst = e.worst.as_ref().map_or("unbounded".to_string(), words);
            o += &format!("  {}  {verdict}: {worst}\n", e.procedure);
        }
        for n in &b.refusals {
            o += &format!("  {}\n", n.human());
        }
    }
    let verdict = ["FAILED", "ok"][usize::from(g.ok)];
    o += &format!("{file}: {verdict} (laws checked: {})\n", g.laws.join(", "));
    o
}

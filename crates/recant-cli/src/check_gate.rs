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
//! object below is the budget file's alone.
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
use crate::args::{CheckCmd, EnergyOpts, HINT};
use crate::check_prove::{Proofs, prove_explained, prove_file};
use crate::cost::{self, priced};
use crate::cost_render::counts;
use crate::energy_notes::{Note, words};
use crate::exit::Exit;
use crate::profile_energy;
use crate::project;
use crate::sarif::{self, OutputFormat};
use crate::source_budget;
use crate::stages;
use recant_energy::Range;
use recant_mir::cost::{CLASSES, Events};
use recant_syntax::attrs::DENY_LOSS;
use recant_syntax::laws::{
    BY_BUDGET, BY_CHECK, BY_COST, BY_DENY, BY_EDITION, BY_PARK, BY_SPEC, checked_by, strings,
};
use recant_syntax::render::{json_all, string};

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
}

/// `recant check`.
pub fn command(c: &CheckCmd) -> Result<Exit, Exit> {
    if c.explain && !c.prove {
        return Err(stages::fail(
            Exit::Usage,
            format!("`--explain` needs `--prove` {HINT}"),
        ));
    }
    let src = stages::read(&c.file)?;
    let mut ds = stages::diagnose_file(&c.file, &src)?
        .err()
        .unwrap_or_default();
    let clean = ds.is_empty();
    let manifest = if clean {
        project::configuration(&c.file)?
    } else {
        project::for_file(&c.file).ok().flatten()
    };
    let budgets = project::defaults(manifest.as_ref(), c.budgets.clone(), |m| {
        m.energy.budgets.as_ref()
    })
    .map_err(|e| stages::fail(Exit::Usage, e))?;
    let params = project::defaults(manifest.as_ref(), c.params.clone(), |m| {
        m.energy.params.as_ref()
    })
    .map_err(|e| stages::fail(Exit::Usage, e))?;
    // a program with no `#` and no `import` has no attribute
    let denied = match clean && (src.contains('#') || src.contains("import")) {
        true => analyze_deny::denied_file(&c.file, &src),
        false => analyze_deny::Denied::default(),
    };
    if clean && denied.names.is_empty() && c.params.is_some() && budgets.is_none() {
        let why = format!("`--params` is for --budgets or a program with {DENY_LOSS} {HINT}");
        return Err(stages::fail(Exit::Usage, why));
    }
    if !denied.names.is_empty() {
        let set = params.as_deref();
        ds.extend(analyze_deny::diagnostics(&c.file, &src, &denied, set)?);
    }
    let (own, budgeted_in_source) = match clean {
        true => source_budget::diagnostics(&c.file, &src)?,
        false => (Vec::new(), false),
    };
    ds.extend(own);
    let gate = c.prove || budgets.is_some();
    match (c.format, gate) {
        (OutputFormat::Json, false) => stages::say(&format!("{}\n", json_all(&ds, &src)))?,
        (OutputFormat::Sarif, false) => {
            stages::say(&sarif::report_check(&c.file, &src, &ds, None, None))?;
        }
        (OutputFormat::Sarif, true) => {}
        _ => stages::report(&c.file, &ds, &src),
    }
    if !gate {
        return Ok([Exit::Ok, Exit::Diagnostics][usize::from(!ds.is_empty())]);
    }
    let proofs = match c.prove && clean {
        true => {
            let lines: Vec<_> = crate::named_runs::runs_with_io(&c.file, &src)
                .map_err(|e| stages::fail(Exit::Usage, format!("{}: {e}", c.file)))?
                .into_iter()
                .map(|v| v.run)
                .collect();
            let prove = if c.explain {
                prove_explained
            } else {
                prove_file
            };
            Some(prove(&c.file, &src, &lines))
        }
        false => None,
    };
    let budgets = match (&budgets, clean) {
        (Some(f), true) => Some(budgeted(&c.file, f, params.as_deref(), false)?),
        _ => None,
    };
    let ok = ds.is_empty()
        && proofs.as_ref().is_none_or(Proofs::ok)
        && budgets.as_ref().is_none_or(|b| b.refusals.is_empty());
    let mut passes = vec![BY_CHECK, BY_PARK, BY_EDITION];
    if !denied.names.is_empty() {
        passes.push(BY_DENY);
    }
    if proofs.is_some() {
        passes.push(BY_SPEC);
    }
    if budgets.is_some() || budgeted_in_source {
        passes.extend([BY_COST, BY_BUDGET]);
    }
    let laws = checked_by(&passes);
    if c.format != OutputFormat::Sarif
        && let Some(e) = proofs.as_ref().and_then(|p| p.error.as_ref())
    {
        warn!("recant: {}: --prove: {e}", c.file);
    }
    let text = match c.format {
        OutputFormat::Json => {
            let ds = json_all(&ds, &src).replace('\n', "");
            let proofs = proofs
                .as_ref()
                .map_or("null".to_string(), |p| p.json_explained(c.explain));
            let budgets = budgets.as_ref().map_or("null".to_string(), budgets_json);
            format!(
                "{{\"ok\":{ok},\"file\":{},\"laws_checked\":{},\"diagnostics\":{ds},\"proofs\":{proofs},\"budgets\":{budgets}}}\n",
                string(&c.file),
                strings(&laws)
            )
        }
        OutputFormat::Sarif => {
            sarif::report_check(&c.file, &src, &ds, proofs.as_ref(), budgets.as_ref())
        }
        OutputFormat::Human => human(&c.file, ok, &laws, proofs.as_ref(), budgets.as_ref()),
    };
    stages::say(&text)?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(!ok)])
}

/// The budget verdict of the native program `file` under the budget file
/// `budgets` (`recant cost`'s inference and refusals), and with
/// `in_source` its own `#[budget(...)]` limits too.
pub(crate) fn budgeted(
    file: &str,
    budgets: &str,
    params: Option<&str>,
    in_source: bool,
) -> Result<Budgets, Exit> {
    let (params, _) = profile_energy::params(&EnergyOpts {
        params: params.map(String::from),
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let (c, root) = cost::costed(file, None, false)?;
    let mut bs = cost::budgets(Some(budgets), root.as_deref())?;
    let from_file = bs.len();
    if in_source {
        bs.extend(source_budget::read(file, &c));
    }
    let refusals = cost::refused(&c, &bs)?;
    let mut out = Budgets {
        file: budgets.to_string(),
        program: c.id.clone(),
        label: None,
        entries: Vec::new(),
        refusals,
    };
    for (i, b) in bs.iter().enumerate().filter(|(_, b)| b.program == c.id) {
        let Some((p, _)) = c.procs().find(|(_, n)| *n == b.proc) else {
            continue;
        };
        let worst = c.costs.of(p).as_ref().ok().copied();
        let aj = match &worst {
            Some(e) => {
                let (r, l) = priced(&params, e).map_err(|e| stages::fail(Exit::Usage, e))?;
                out.label = Some(l);
                Some(r)
            }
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
    if out.entries.iter().all(|e| e.source) {
        warn!(
            "recant: {budgets}: no budget names `{}`: no entry point is checked",
            c.id
        );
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

fn human(
    file: &str,
    ok: bool,
    laws: &[&str],
    proofs: Option<&Proofs>,
    budgets: Option<&Budgets>,
) -> String {
    let mut o = String::new();
    if let Some(p) = proofs {
        let solver = p.solver.as_deref().unwrap_or("no solver");
        o += &format!("{file}: prove: {solver}: contracts: {}\n", p.contract_count);
        for r in &p.results {
            o += &format!("  {}\n", r.human());
            if let Some(example) = &r.counterexample {
                o += &example.human();
            }
        }
    }
    if let Some(b) = budgets {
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
    let verdict = ["FAILED", "ok"][usize::from(ok)];
    o += &format!("{file}: {verdict} (laws checked: {})\n", laws.join(", "));
    o
}

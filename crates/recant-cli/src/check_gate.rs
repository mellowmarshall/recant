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
use recant_ast::diag::{Code, Diagnostic};
use recant_energy::Range;
use recant_mir::cost::{CLASSES, Events};
use recant_syntax::attrs::DENY_LOSS;
use recant_syntax::laws::{
    BY_BUDGET, BY_CHECK, BY_COST, BY_DENY, BY_EDITION, BY_PARK, BY_SPEC, checked_by, strings,
};
use recant_syntax::render::{json_all, string};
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
}

pub(crate) struct Diagnosed {
    pub(crate) ds: Vec<Diagnostic>,
    pub(crate) library: bool,
    stub: Option<&'static str>,
    clean: bool,
    denied: bool,
    budgets: Option<String>,
    params: Option<String>,
    in_source: bool,
}

impl Diagnosed {
    pub(crate) fn gated(&self, c: &CheckCmd) -> bool {
        c.prove || self.budgets.is_some()
    }
}

pub(crate) struct Gate {
    pub(crate) ok: bool,
    pub(crate) laws: Vec<&'static str>,
    pub(crate) proofs: Option<Proofs>,
    pub(crate) budgets: Option<Budgets>,
}

/// `recant check`.
pub fn command(c: &CheckCmd) -> Result<Exit, Exit> {
    if c.explain && !c.prove {
        return Err(stages::fail(
            Exit::Usage,
            format!("`--explain` needs `--prove` {HINT}"),
        ));
    }
    let (file, src) = match c.files.as_slice() {
        [] if c.stdin => (c.stdin_filepath.as_deref().unwrap_or("-"), read_stdin()?),
        [one] if !c.stdin && !std::fs::metadata(one).is_ok_and(|m| m.is_dir()) => {
            (one.as_str(), stages::read(one)?)
        }
        _ => return crate::check_batch::command(c),
    };
    let d = diagnose(c, file, &src, c.stdin)?;
    let ds = &d.ds;
    let gated = d.gated(c);
    match (c.format, gated) {
        (OutputFormat::Json, false) => stages::say(&format!("{}\n", json_all(ds, &src)))?,
        (OutputFormat::Sarif, false) => {
            stages::say(&sarif::report_check(file, &src, ds, None, None))?;
        }
        (OutputFormat::Sarif, true) => {}
        _ => stages::report(file, ds, &src),
    }
    if !gated {
        return Ok([Exit::Ok, Exit::Diagnostics][usize::from(!ds.is_empty())]);
    }
    let g = gate(c, file, &src, &d)?;
    let text = match c.format {
        OutputFormat::Json => format!(
            "{{\"ok\":{},\"file\":{},\"laws_checked\":{},\"diagnostics\":{},\"proofs\":{},\"budgets\":{}}}\n",
            g.ok,
            string(file),
            strings(&g.laws),
            json_all(ds, &src).replace('\n', ""),
            proofs_json(c, &g),
            g.budgets.as_ref().map_or("null".to_string(), budgets_json),
        ),
        OutputFormat::Sarif => {
            sarif::report_check(file, &src, ds, g.proofs.as_ref(), g.budgets.as_ref())
        }
        OutputFormat::Human => human(file, &g),
    };
    stages::say(&text)?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(!g.ok)])
}

#[doc = "The source on standard input."]
pub(crate) fn read_stdin() -> Result<String, Exit> {
    std::io::read_to_string(std::io::stdin().lock())
        .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))
}

#[doc = "The diagnostics of `src`, named `file`; `stdin` is a source that is not `file` on disk."]
pub(crate) fn diagnose(
    c: &CheckCmd,
    file: &str,
    src: &str,
    stdin: bool,
) -> Result<Diagnosed, Exit> {
    let mut ds = stages::diagnose_file(file, src)?.err().unwrap_or_default();
    let mut library = false;
    let mut stub = None;
    let mut effective = Cow::Borrowed(src);
    if c.library
        && !ds.is_empty()
        && let Some(s) = crate::source_entry::library_stub(src)
    {
        library = true;
        stub = Some(s);
        let shimmed = format!("{src}{s}");
        let stubbed = (stages::diagnose_file(file, &shimmed)?)
            .err()
            .unwrap_or_default();
        let real: Vec<_> = (stubbed.iter())
            .filter(|d| d.span.end <= src.len())
            .cloned()
            .collect();
        if stubbed.is_empty() || !real.is_empty() {
            ds = real;
        }
        effective = Cow::Owned(shimmed);
    }
    let clean = ds.is_empty();
    let manifest = if clean {
        project::configuration(file)?
    } else {
        project::for_file(file).ok().flatten()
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
        true => analyze_deny::denied_file(file, &effective),
        false => analyze_deny::Denied::default(),
    };
    if clean && denied.names.is_empty() && c.params.is_some() && budgets.is_none() {
        let why = format!("`--params` is for --budgets or a program with {DENY_LOSS} {HINT}");
        return Err(stages::fail(Exit::Usage, why));
    }
    if !denied.names.is_empty() {
        let unmeasured = match (library, stdin) {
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
                    ds.push(Diagnostic {
                        code: Code::ThermodynamicLoss,
                        span: name.span,
                        message: format!("{DENY_LOSS} on `{}` {why}", name.text),
                        expected: Vec::new(),
                    });
                }
            }
        } else {
            let set = params.as_deref();
            ds.extend(analyze_deny::diagnostics(file, src, &denied, set)?);
        }
    }
    let (own, in_source) = match clean {
        true => source_budget::diagnostics(file, &effective)?,
        false => (Vec::new(), false),
    };
    ds.extend(own.into_iter().filter(|d| d.span.end <= src.len()));
    if clean && c.zero_burn {
        ds.extend(crate::zero_burn::diagnostics(file, src, &effective)?);
    }
    Ok(Diagnosed {
        ds,
        library,
        stub,
        clean,
        denied: !denied.names.is_empty(),
        budgets,
        params,
        in_source,
    })
}

pub(crate) fn gate(c: &CheckCmd, file: &str, src: &str, d: &Diagnosed) -> Result<Gate, Exit> {
    let effective = match d.stub {
        Some(s) if d.library => Cow::Owned(format!("{src}{s}")),
        _ => Cow::Borrowed(src),
    };
    let proofs = match c.prove && d.clean {
        true => {
            let lines: Vec<_> = crate::named_runs::runs_with_io(file, &effective)
                .map_err(|e| stages::fail(Exit::Usage, format!("{file}: {e}")))?
                .into_iter()
                .map(|v| v.run)
                .collect();
            let prove = if c.explain {
                prove_explained
            } else {
                prove_file
            };
            Some(prove(file, &effective, &lines))
        }
        false => None,
    };
    let budgets = match (&d.budgets, d.clean) {
        (Some(f), true) => Some(budgeted_source(
            file,
            &effective,
            d.library && d.stub.is_some(),
            f,
            d.params.as_deref(),
            false,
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
    if c.format != OutputFormat::Sarif
        && let Some(e) = proofs.as_ref().and_then(|p| p.error.as_ref())
    {
        warn!("recant: {file}: --prove: {e}");
    }
    Ok(Gate {
        ok,
        laws: checked_by(&passes),
        proofs,
        budgets,
    })
}

pub(crate) fn proofs_json(c: &CheckCmd, g: &Gate) -> String {
    (g.proofs.as_ref()).map_or("null".to_string(), |p| p.json_explained(c.explain))
}

fn budgeted_source(
    file: &str,
    src: &str,
    stubbed: bool,
    budgets: &str,
    params: Option<&str>,
    in_source: bool,
) -> Result<Budgets, Exit> {
    let (id, root) = crate::energy_budget::locate(&anchored(file));
    let k = recant_syntax::contracts::parse_file(std::path::Path::new(file), src)
        .map_err(|_| Exit::Internal)?;
    let (m, map) = recant_mir::lower::lower_contracted(&k).map_err(|_| Exit::Internal)?;
    let c = crate::energy_programs::Costed::new(id, m, Some((src.to_owned(), map)));
    budgeted_costed(
        file,
        c,
        root.as_deref(),
        stubbed,
        budgets,
        params,
        in_source,
    )
}

#[doc = "`file`, or for a name with no file (standard input's) that name under its real directory, so that its program id is the one a file there has."]
fn anchored(file: &str) -> String {
    let path = std::path::Path::new(file);
    let dir = (path.parent().filter(|d| !d.as_os_str().is_empty())).unwrap_or(".".as_ref());
    match (path.exists(), std::fs::canonicalize(dir), path.file_name()) {
        (false, Ok(dir), Some(name)) => dir.join(name).to_string_lossy().into_owned(),
        _ => file.to_owned(),
    }
}

#[doc = "The budget verdict of an already-parsed and lowered native program without re-reading candidate, imports, budgets, or params."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn budgeted_prepared(
    file: &str,
    unnamed_stdin: bool,
    src: &str,
    contracted: &recant_ast::contracts::Contracted,
    m: recant_mir::ir::Module,
    map: recant_mir::lower::SourceMap,
    budgets: &str,
    bs: Vec<crate::energy_budget::Budget>,
    params: &recant_energy::Params,
    in_source: bool,
) -> Result<Budgets, Exit> {
    let (id, root) = cost::located_path(file, unnamed_stdin);
    budgeted_prepared_located(
        file, id, root, None, src, contracted, m, map, budgets, bs, params, in_source,
    )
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
    if let Some(r) = root.as_deref() {
        let others: Vec<_> = bs
            .iter()
            .filter(|b| b.program != id && virtual_id != Some(b.program.as_str()))
            .cloned()
            .collect();
        for b in crate::energy_budget::unmatched(&others, r) {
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
    budgeted_eval(
        file,
        c,
        false,
        budgets,
        bs,
        params,
        in_source,
        Some((src, contracted)),
    )
}

fn budgeted_costed(
    file: &str,
    c: crate::energy_programs::Costed,
    root: Option<&std::path::Path>,
    stubbed: bool,
    budgets: &str,
    params: Option<&str>,
    in_source: bool,
) -> Result<Budgets, Exit> {
    let (params, _) = profile_energy::params(&EnergyOpts {
        params: params.map(String::from),
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let bs = cost::budgets(Some(budgets), root)?;
    budgeted_eval(file, c, stubbed, budgets, bs, &params, in_source, None)
}

#[allow(clippy::too_many_arguments)]
fn budgeted_eval(
    file: &str,
    c: crate::energy_programs::Costed,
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
            Some((src, k)) => bs.extend(source_budget::read_contracted(file, src, k, &c)),
            None => bs.extend(source_budget::read(file, &c)),
        }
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
                let (r, l) = priced(params, e).map_err(|e| stages::fail(Exit::Usage, e))?;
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

//! `recant harness` (#980, slice 3 of #34): the acceptance runner of an
//! agent's task. A task gives a coding agent spec/lang/AGENT_GUIDE.md, the
//! `recant` binary, its golden vectors and its budgets; the agent writes a
//! candidate `.rc` kernel; the harness accepts the candidate only when
//! every gate passes:
//!
//! 1. **Static checks** (L1, L2, L3, L6, L7, L8, L10): syntax, well-formedness and
//!    the park flags (`crate::stages::diagnose`). A candidate with a
//!    diagnostic is refused, and no later gate runs.
//! 2. **Golden vectors**: each task vector forward and backward on R-MIR
//!    and on PISA-T (`crate::harness_vectors`), read from the task's file,
//!    never from the candidate; every vector must pass (L9: the emulator
//!    runs PISA-T bit for bit).
//! 3. **Contracts** (with `--prove`): `crate::check_prove` with the task's
//!    vectors as the runs of the claims; the candidate must state at
//!    least one contract, and live Z3 must prove every one. No Z3, or a
//!    claim refuted, vacuous or undecided, refuses the candidate.
//! 4. **Budgets**: the budget file's entry points of the candidate
//!    (`crate::check_gate`'s verdict, programs named as `recant cost`
//!    names them); at least one entry of the budget file must name the
//!    candidate, and every one must be met, as must every limit of the
//!    candidate's own `#[budget(...)]` attributes (`crate::source_budget`:
//!    they add entries, never replace the task's). The aJ figures carry the parameter set's label
//!    (CALIBRATED where #23's gate is closed at its pick, else UNCALIBRATED).
//! 5. **Zero burn** (with `--zero-burn`): `crate::zero_burn`'s scan of the
//!    candidate; a burn or unburn in its R-MIR, or in a procedure of its
//!    source that is not lowered, refuses the candidate.
//!
//! Gates 2 to 5 all run on a clean candidate, so one verdict names every
//! refusal. The exit is 0 when the candidate is accepted, 1 when a gate
//! refuses it, 2 on a usage error or a vector or budget file that does
//! not read, and 7 when a file cannot be read.

use crate::args::EnergyOpts;
use crate::args_harness::HarnessCmd;
use crate::check_gate::{Budgets, budgeted_prepared_located};
use crate::check_prove::{Proofs, prove_contracted};
use crate::cost;
use crate::energy_budget;
use crate::exit::Exit;
use crate::harness_json::{human, json};
use crate::harness_vectors::{self, Vectors};
use crate::stages::{self, fail};
use recant_mir::lower::lower_contracted;
use recant_mir::park;
use recant_syntax::laws::{BY_BUDGET, BY_CHECK, BY_COST, BY_EDITION, BY_PARK, BY_SPEC, checked_by};
use recant_syntax::render::json_all;
use std::path::Path;

/// The pass of the golden-vector gate's PISA-T runs, in spec/lang/laws.json.
const BY_EMU: &str = "recant_emu";

/// The zero-burn gate's verdict.
pub(crate) struct ZeroBurn {
    /// How many burn and unburn instructions the candidate holds.
    pub(crate) burns: usize,
    /// Each burning procedure once, as the source names it, in scan order.
    pub(crate) procedures: Vec<String>,
}

impl ZeroBurn {
    /// The count and the procedures, as the row and the refusal say them.
    pub(crate) fn words(&self) -> String {
        let procs: Vec<String> = (self.procedures.iter()).map(|p| format!("`{p}`")).collect();
        format!(
            "{} burn/unburn instruction(s) in {}",
            self.burns,
            procs.join(", ")
        )
    }
}

/// The verdict of one candidate.
pub(crate) struct Verdict {
    /// Is the candidate accepted?
    pub(crate) ok: bool,
    /// The candidate file.
    pub(crate) candidate: String,
    /// The laws the gates that ran enforce.
    pub(crate) laws: Vec<&'static str>,
    /// The diagnostics, as recant-syntax's JSON array on one line.
    pub(crate) diagnostics: String,
    /// How many diagnostics there are.
    pub(crate) diagnostic_count: usize,
    /// The golden-vector gate's verdict; `None` when it did not run.
    pub(crate) vectors: Option<Vectors>,
    /// The contract gate's verdict; `None` when it did not run.
    pub(crate) proofs: Option<Proofs>,
    /// The budget gate's verdict; `None` when it did not run.
    pub(crate) budgets: Option<Budgets>,
    /// Was the zero-burn gate asked for (`--zero-burn`)?
    pub(crate) zero_burn_asked: bool,
    /// The zero-burn gate's verdict; `None` when it did not run.
    pub(crate) zero_burn: Option<ZeroBurn>,
    /// Each refusing gate and why, in gate order.
    pub(crate) rejections: Vec<(&'static str, String)>,
}

/// `recant harness`.
pub fn command(c: &HarnessCmd) -> Result<Exit, Exit> {
    let name = c.path();
    let vec_text = stages::read(&c.vectors)?;
    let budget_text = stages::read(&c.budgets)?;
    let parsed_budgets =
        energy_budget::parse(&budget_text, &c.budgets).map_err(|e| fail(Exit::Usage, e))?;
    let is_named_vecs = vec_text.lines().any(crate::named_runs::named);
    let flat_lines = if !is_named_vecs {
        Some(harness_vectors::parse_flat(&c.vectors, &vec_text)?)
    } else {
        harness_vectors::check_named_syntax(&c.vectors, &vec_text)?;
        None
    };
    let (params, _) = crate::profile_energy::params(&EnergyOpts {
        params: c.params.clone(),
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let (src, manifest_res) = if c.stdin {
        let m = crate::project::configuration(name)?;
        (crate::check_gate::read_stdin()?, Ok(m))
    } else {
        let src = stages::read(&c.candidate)?;
        (src, crate::project::for_file(name))
    };
    let unnamed_stdin = c.stdin && c.stdin_filepath.is_none();
    let parse_path = if unnamed_stdin {
        Path::new("")
    } else {
        Path::new(name)
    };
    let (manifest, parsed) = match manifest_res {
        Ok(m) => {
            let parsed = recant_syntax::contracts::parse_file_with_layout_manifest(
                parse_path,
                &src,
                is_named_vecs,
                m.clone(),
            );
            (m, parsed)
        }
        Err(e) => (
            None,
            Err(vec![recant_ast::diag::Diagnostic::new(
                recant_ast::diag::Code::Import,
                recant_ast::span::Span::default(),
                e,
            )]),
        ),
    };
    let (ds, clean) = match parsed {
        Err(ds) => (ds, None),
        Ok((contracted, layout, _imports)) => match lower_contracted(&contracted) {
            Err(ds) => (ds, None),
            Ok((m, map)) => {
                let park_ds = stages::checked(&m, |ch| Ok(park::diagnostics(ch, &map)))?;
                if park_ds.is_empty() {
                    (Vec::new(), Some((contracted, layout, m, map)))
                } else {
                    (park_ds, None)
                }
            }
        },
    };
    if !c.json {
        stages::report(name, &ds, &src);
    }
    let mut v = Verdict {
        ok: false,
        candidate: name.to_owned(),
        laws: Vec::new(),
        diagnostics: json_all(&ds, &src).replace('\n', ""),
        diagnostic_count: ds.len(),
        vectors: None,
        proofs: None,
        budgets: None,
        zero_burn_asked: c.zero_burn,
        zero_burn: None,
        rejections: Vec::new(),
    };
    let mut passes = vec![BY_CHECK, BY_PARK, BY_EDITION];
    if let Some((contracted, layout, m, map)) = clean {
        let lines = match flat_lines {
            Some(lines) => lines,
            None => match layout {
                Some(Ok(layout)) => {
                    harness_vectors::parse_named_with_layout(&c.vectors, &vec_text, layout, &m)?
                }
                Some(Err(ds)) => {
                    let msg = recant_syntax::render::human_all(&ds, &src);
                    return Err(fail(
                        Exit::Usage,
                        format!("{}: {}", c.vectors, msg.trim_end()),
                    ));
                }
                None => harness_vectors::parse_named(&c.vectors, &vec_text, name, &src, &m)?,
            },
        };
        v.vectors = Some(harness_vectors::gate(&c.vectors, &m, &lines)?);
        passes.push(BY_EMU);
        if c.prove {
            v.proofs = Some(prove_contracted(&contracted, &src, &lines));
            passes.push(BY_SPEC);
        }
        if c.zero_burn {
            let report = crate::zero_burn::scan(&m, Some(&map), &src, &contracted.origins);
            let mut procedures: Vec<String> = Vec::new();
            for site in report.sites {
                if !procedures.contains(&site.proc_display) {
                    procedures.push(site.proc_display);
                }
            }
            v.zero_burn = Some(ZeroBurn {
                burns: report.burns,
                procedures,
            });
        }
        let (id, root) = cost::located_path_with_manifest(name, unnamed_stdin, manifest.as_ref());
        v.budgets = Some(budgeted_prepared_located(
            name,
            id,
            root,
            None,
            &src,
            &contracted,
            m,
            map,
            &c.budgets,
            parsed_budgets,
            &params,
            true,
        )?);
        passes.extend([BY_COST, BY_BUDGET]);
    }
    v.laws = checked_by(&passes);
    v.rejections = rejections(&v);
    v.ok = v.rejections.is_empty();
    stages::say(&match c.json {
        true => json(&v),
        false => human(&v),
    })?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(!v.ok)])
}

/// Each gate of `v` that refuses the candidate, and why.
fn rejections(v: &Verdict) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if v.diagnostic_count > 0 {
        let why = format!(
            "{} diagnostics: fix each by its hint; no later gate runs",
            v.diagnostic_count
        );
        out.push(("static", why));
    }
    if let Some(x) = v.vectors.as_ref().filter(|x| !x.ok()) {
        let why = format!("{} of {} vectors fail", x.failed, x.vector_count);
        out.push(("vectors", why));
    }
    if let Some(p) = &v.proofs {
        let not: Vec<&str> = (p.results.iter())
            .filter(|r| r.outcome != "proved")
            .map(|r| r.procedure.as_str())
            .collect();
        let why = match (&p.error, p.contract_count) {
            (Some(e), _) => Some(e.clone()),
            (None, 0) => Some(
                "the candidate states no contract: the harness needs at least one, proved".into(),
            ),
            (None, _) if !not.is_empty() => Some(format!("not proved: {}", not.join(", "))),
            (None, _) => None,
        };
        out.extend(why.map(|w| ("contracts", w)));
    }
    if let Some(b) = &v.budgets {
        let over: Vec<&str> = b.refusals.iter().map(|n| n.proc.as_str()).collect();
        if b.entries.iter().all(|e| e.source) {
            let why = format!("no budget of {} names `{}`", b.file, b.program);
            out.push(("budgets", why));
        } else if !over.is_empty() {
            let why = format!("over its budget or unbounded: {}", over.join(", "));
            out.push(("budgets", why));
        }
    }
    if let Some(z) = v.zero_burn.as_ref().filter(|z| z.burns > 0) {
        out.push(("zero_burn", z.words()));
    }
    out
}

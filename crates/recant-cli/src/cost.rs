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
//! simulation gate, #23, is closed at the set's pick, else UNCALIBRATED). The counts map to the set's classes: `data` to
//! `forward` (the set prices `uncompute` the same), `erased_bits / 32`
//! to `burn`, `parks` to `park`, `memory` and `control` to theirs;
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
//! "diagnostics": [NOTE, ...]}`.

use crate::energy_budget::{self, Budget};
use crate::energy_notes::{Note, blame, words};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_energy::{Params, Range, Reference, WORD_BITS, estimate, label};
use recant_mir::cost::Events;
use recant_mir::lower::lower_contracted;
use recant_syntax::render::string;
use std::path::{Path, PathBuf};

/// The aJ range of `e` under `p`, and the figure's label.
pub fn priced(p: &Params, e: &Events) -> Result<(Range, String), String> {
    let [data, bits, _, parks, memory, control] = e.0;
    let counts = [
        ("forward", data),
        ("uncompute", 0),
        ("burn", bits / WORD_BITS),
        ("park", parks),
        ("memory", memory),
        ("control", control),
    ];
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

/// The program `file` (`lift`: a function of LLVM IR `file`), with its
/// id from its repository root (`energy_budget::locate`), and that root.
pub fn costed(file: &str, lift: Option<&str>) -> Result<(Costed, Option<PathBuf>), Exit> {
    let src = stages::read(file)?;
    let (id, root) = energy_budget::locate(file);
    let Some(func) = lift else {
        let m = stages::module(file, &src, false)?;
        let p = recant_syntax::contracts::parse_file(Path::new(file), &src)
            .map_err(|_| Exit::Internal)?;
        let (_, map) = lower_contracted(&p).map_err(|_| Exit::Internal)?;
        return Ok((Costed::new(id, m, Some((src, map))), root));
    };
    let l = recant_lift::lift(&src, func)
        .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
    Ok((Costed::lifted(format!("{id}@{func}"), l), root))
}

/// The budgets: `--budgets FILE` (which must exist), else
/// [`energy_budget::PATH`] at the program's repository root, if there is
/// one. A budget that names no program under the root is warned of.
pub fn budgets(path: Option<&str>, root: Option<&Path>) -> Result<Vec<Budget>, Exit> {
    let default = root.map(|r| r.join(energy_budget::PATH).to_string_lossy().into_owned());
    let Some(file) = path.map(String::from).or(default) else {
        return Ok(Vec::new());
    };
    let bs = energy_budget::read(&file, path.is_some()).map_err(|e| fail(Exit::Usage, e))?;
    if let Some(r) = root {
        for b in energy_budget::unmatched(&bs, r) {
            warn!(
                "recant: {}:{}: warning: no program `{}` under {}: this budget checks nothing",
                b.file,
                b.line,
                b.program,
                r.display()
            );
        }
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
    let path = crate::project::defaults(manifest.as_ref(), path.map(String::from), |m| {
        m.energy.budgets.as_ref()
    })
    .map_err(|e| fail(Exit::Usage, e))?;
    let mut bs = budgets(path.as_deref(), root)?;
    bs.extend(crate::source_budget::read(file, c));
    Ok(bs)
}

/// `recant build`'s budget gate for the native program `file`.
pub fn gate(file: &str, budgets_file: Option<&str>) -> Result<(), Exit> {
    let (c, root) = costed(file, None)?;
    let bs = with_source(file, &c, budgets_file, root.as_deref())?;
    let notes = refused(&c, &bs)?;
    for n in &notes {
        warn!("{}", n.human());
    }
    match notes.is_empty() {
        true => Ok(()),
        false => Err(Exit::Diagnostics),
    }
}

/// `recant cost`.
pub fn command(
    file: &str,
    lift: Option<&str>,
    json: bool,
    budgets_file: Option<&str>,
    params: &Params,
) -> Result<Exit, Exit> {
    let (c, root) = costed(file, lift)?;
    let refusals = refused(&c, &with_source(file, &c, budgets_file, root.as_deref())?)?;
    let mut rows = Vec::new();
    let mut set_label = String::new();
    for (p, name) in c.procs() {
        let (worst, why, aj) = match c.costs.of(p) {
            Ok(e) => {
                let (r, l) = priced(params, e).map_err(|e| fail(Exit::Usage, e))?;
                set_label = l;
                (Some(*e), None, Some(r))
            }
            Err(u) => (
                None,
                Some(format!("{}: {}", c.place(p, u.site()), u.reason(&c.module))),
                None,
            ),
        };
        let under = c.under_contract(p);
        rows.push((name.to_string(), worst, why, aj, under));
    }
    let notes: Vec<Note> = blame(&c)
        .into_iter()
        .chain(refusals.iter().cloned())
        .collect();
    let branch_words = c.module.branch_token_words();
    let text = match json {
        true => json_form(&c.id, &set_label, branch_words, &rows, &notes),
        false => table(&c.id, &set_label, branch_words, &rows, &notes),
    };
    stages::say(&text)?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(!refusals.is_empty())])
}

/// One procedure's row: its name, worst case or reason, aJ range, and
/// worst case under the entry contract.
type Row = (
    String,
    Option<Events>,
    Option<String>,
    Option<Range>,
    Option<Result<Events, String>>,
);

/// The JSON object of `e`'s counts.
pub fn counts(e: &Events) -> String {
    let kv: Vec<String> = recant_mir::cost::CLASSES
        .iter()
        .zip(e.0)
        .map(|(c, n)| format!("{}:{n}", string(c)))
        .collect();
    format!("{{{}}}", kv.join(","))
}

fn table(id: &str, set: &str, branch_words: usize, rows: &[Row], notes: &[Note]) -> String {
    let mut o = format!("{id}: worst case per procedure (event counts; aJ {set})\n");
    for (name, worst, why, aj, under) in rows {
        o += &match (worst, why, aj) {
            (Some(e), _, Some(r)) => {
                format!("  {name}  {}  aJ {:.3e}..{:.3e}\n", words(e), r.lo, r.hi)
            }
            (_, Some(w), _) => format!("  {name}  unbounded: {w}\n"),
            _ => String::new(),
        };
        o += &match under {
            Some(Ok(u)) => format!("  {name}  under the entry contract: {}\n", words(u)),
            Some(Err(w)) => format!("  {name}  under the entry contract: none ({w})\n"),
            None => String::new(),
        };
    }
    if branch_words != 0 {
        o += &format!("branch-token word slots: {branch_words}\n");
    }
    o += "statements:\n";
    for n in notes {
        o += &format!("  {}\n", n.human());
    }
    o
}

fn json_form(id: &str, set: &str, branch_words: usize, rows: &[Row], notes: &[Note]) -> String {
    let procs: Vec<String> = rows
        .iter()
        .map(|(name, worst, why, aj, under)| {
            let worst = worst.as_ref().map_or("null".to_string(), counts);
            let (under, unbounded) = match under {
                Some(Ok(e)) => (counts(e), "null".to_string()),
                Some(Err(w)) => ("null".to_string(), string(w)),
                None => ("null".to_string(), "null".to_string()),
            };
            let why = why.as_deref().map_or("null".to_string(), string);
            let aj = aj.map_or("null".to_string(), |r| {
                format!("{{\"lo\":{:e},\"hi\":{:e}}}", r.lo, r.hi)
            });
            format!(
                "{{\"name\":{},\"worst\":{worst},\"unbounded\":{why},\"aj\":{aj},\"contract\":{under},\"contract_unbounded\":{unbounded}}}",
                string(name)
            )
        })
        .collect();
    let ds: Vec<String> = notes.iter().map(Note::json).collect();
    let branch = if branch_words == 0 {
        String::new()
    } else {
        format!("\"branch_token_words\":{branch_words},")
    };
    format!(
        "{{\"program\":{},\"label\":{},{branch}\"procedures\":[{}],\"diagnostics\":[\n{}\n]}}\n",
        string(id),
        string(set),
        procs.join(","),
        ds.join(",\n")
    )
}

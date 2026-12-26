//! The forms of `recant cost`'s report ([`crate::cost`] states each
//! figure): the table for people, the JSON object (`--json`, schema in
//! [`crate::cost`]) and the GitHub-Flavored Markdown report (`--markdown`).

use crate::args_cost::CostFormat;
use crate::energy_notes::{Note, words};
use recant_energy::Range;
use recant_mir::cost::{CLASSES, Events};
use recant_syntax::render::string;

/// One procedure's row: its name, worst case or reason, aJ range, and
/// worst case under the entry contract.
pub type Row = (
    String,
    Option<Events>,
    Option<String>,
    Option<Range>,
    Option<Result<Events, String>>,
);

/// What a report shows.
pub struct Report<'a> {
    /// The program's id.
    pub id: &'a str,
    /// The parameter set's label.
    pub label: &'a str,
    /// The branch-token word slots of the module.
    pub branch_words: usize,
    /// The procedures shown.
    pub rows: &'a [Row],
    /// The notes and refusals shown.
    pub notes: &'a [Note],
    /// Whether the per-statement notes are left out (`--summary`).
    pub summary: bool,
}

/// The report `r` in `format`.
pub fn render(format: CostFormat, r: &Report) -> String {
    match format {
        CostFormat::Human => table(r),
        CostFormat::Json => json_form(r),
        CostFormat::Markdown => markdown(r),
    }
}

/// The JSON object of `e`'s counts.
pub fn counts(e: &Events) -> String {
    let kv: Vec<String> = CLASSES
        .iter()
        .zip(e.0)
        .map(|(c, n)| format!("{}:{n}", string(c)))
        .collect();
    format!("{{{}}}", kv.join(","))
}

fn table(r: &Report) -> String {
    let mut o = format!(
        "{}: worst case per procedure (event counts; aJ {})\n",
        r.id, r.label
    );
    for (name, worst, why, aj, under) in r.rows {
        o += &match (worst, why, aj) {
            (Some(e), _, Some(a)) => {
                format!("  {name}  {}  aJ {:.3e}..{:.3e}\n", words(e), a.lo, a.hi)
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
    if r.branch_words != 0 {
        o += &format!("branch-token word slots: {}\n", r.branch_words);
    }
    if r.summary && r.notes.is_empty() {
        return o;
    }
    o += "statements:\n";
    for n in r.notes {
        o += &format!("  {}\n", n.human());
    }
    o
}

fn json_form(r: &Report) -> String {
    let procs: Vec<String> = r
        .rows
        .iter()
        .map(|(name, worst, why, aj, under)| {
            let worst = worst.as_ref().map_or("null".to_string(), counts);
            let (under, unbounded) = match under {
                Some(Ok(e)) => (counts(e), "null".to_string()),
                Some(Err(w)) => ("null".to_string(), string(w)),
                None => ("null".to_string(), "null".to_string()),
            };
            let why = why.as_deref().map_or("null".to_string(), string);
            let aj = aj.map_or("null".to_string(), |a| {
                format!("{{\"lo\":{:e},\"hi\":{:e}}}", a.lo, a.hi)
            });
            format!(
                "{{\"name\":{},\"worst\":{worst},\"unbounded\":{why},\"aj\":{aj},\"contract\":{under},\"contract_unbounded\":{unbounded}}}",
                string(name)
            )
        })
        .collect();
    let ds: Vec<String> = r.notes.iter().map(Note::json).collect();
    let branch = if r.branch_words == 0 {
        String::new()
    } else {
        format!("\"branch_token_words\":{},", r.branch_words)
    };
    format!(
        "{{\"program\":{},\"label\":{},{branch}\"procedures\":[{}],\"diagnostics\":[\n{}\n]}}\n",
        string(r.id),
        string(r.label),
        procs.join(","),
        ds.join(",\n")
    )
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

fn markdown(r: &Report) -> String {
    let mut o = format!("## Cost: `{}`", cell(r.id));
    if !r.label.is_empty() {
        o += &format!(" (aJ {})", cell(r.label));
    }
    let line = |first: String, classes: Vec<String>, last: String| {
        format!("| {first} | {} | {last} |\n", classes.join(" | "))
    };
    let each = |s: &str| vec![s.to_string(); CLASSES.len()];
    let title = |c: &&str| c[..1].to_uppercase() + &c[1..].replace('_', " ");
    let titles = CLASSES.iter().map(title).collect();
    o += "\n\n";
    o += &line("Procedure".into(), titles, "aJ range".into());
    o += &line("---".into(), each("---:"), "---:".into());
    let mut unbounded = Vec::new();
    let mut contract = Vec::new();
    for (name, worst, why, aj, under) in r.rows {
        let name = format!("`{}`", cell(name));
        match (worst, aj) {
            (Some(e), Some(a)) => {
                let ns = e.0.iter().map(u64::to_string).collect();
                o += &line(name.clone(), ns, format!("{:.3e}..{:.3e}", a.lo, a.hi));
            }
            _ => {
                let mut cs = each("—");
                cs[0] = "unbounded".into();
                o += &line(name.clone(), cs, "—".into());
            }
        }
        if let Some(w) = why {
            unbounded.push(format!("- {name}: {}\n", cell(w)));
        }
        match under {
            Some(Ok(u)) => contract.push(format!("- {name}: {}\n", words(u))),
            Some(Err(w)) => contract.push(format!("- {name}: none ({})\n", cell(w))),
            None => {}
        }
    }
    for (title, items) in [
        ("Unbounded", unbounded),
        ("Under the entry contract", contract),
    ] {
        if !items.is_empty() {
            o += &format!("\n{title}:\n\n{}", items.concat());
        }
    }
    if r.branch_words != 0 {
        o += &format!("\nBranch-token word slots: {}\n", r.branch_words);
    }
    if !r.notes.is_empty() {
        o += "\n### Diagnostics\n\n";
        for n in r.notes {
            o += &format!("- {}\n", cell(&n.human()));
        }
    }
    o
}

pub(crate) fn priced_report(
    a: &crate::args_cost::CostCmd,
    c: &crate::energy_programs::Costed,
    params: &recant_energy::Params,
    refusals: &[Note],
) -> Result<String, crate::exit::Exit> {
    use crate::cost::{priced, report_label};
    use crate::energy_notes::blame;
    use crate::exit::Exit;
    use crate::stages::fail;
    use recant_ast::diag::Code;

    let picked = |n: &str| a.proc.as_deref().is_none_or(|p| p == n);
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
    let notes: Vec<Note> = blame(c)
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
    Ok(render(a.format, &report))
}

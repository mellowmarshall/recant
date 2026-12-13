//! The two forms of `recant analyze` ([`crate::analyze`] states the
//! rules): a table for people, and JSON (`--json`). Every figure is
//! labelled by its parameter set (`recant_energy::label`) with the tags
//! that carry it, as `recant profile --energy` does. This is the one
//! statement of the JSON schema, `recant-analyze/7` (2: each site's `rust`
//! line and `cmos`, #266; 3: the set's own calibration, `"set"`, `"gate"`
//! and `"omitted"`, #23; 4: `"opt"`, #344; 5: real `"erasure_sites"` array
//! and per-procedure `"eta_breakeven"`, #52; 6: `"deny"`, #1015; 7: the
//! `io` class, #483):
//!
//! ```text
//! {
//!   "schema": "recant-analyze/7",
//!   "calibration": "CALIBRATED" | "UNCALIBRATED", "set": STRING,   the set's calibration line
//!   "gate": "open" | "closed", "omitted": STRING | null,             as in profile_energy's schema
//!   "file": STRING, "lift": STRING | null,
//!   "opt": OPT | null,                     --lift with --opt (profile_json's OPT)
//!   "params": STRING,                      the parameter set's file
//!   "cmos": "measured" | "given" | "forward",   main's N_CMOS: --cmos-rv32, --cmos-ops, or none
//!   "lines_of": STRING,                    the file whose lines the sites name
//!   "erasure_sites": [ERASURE, ...],       source lines with burn steps ([] when 0 burn)
//!   "deny": DENY | null,                   the thermodynamic-loss gate (crate::analyze_deny's DENY)
//!   "levels": { "rmir": LEVEL, "pisa": LEVEL }
//! }
//! LEVEL = { "totals": CLASSES, "stopped": STRING | null, "procs": [PROC, ...] }
//! PROC = {
//!   "name": STRING,
//!   "own": CLASSES,                        its own steps (exclusive)
//!   "inclusive": CLASSES,                  with its callees' steps
//!   "figure": FIGURE | null, "why_none": STRING | null,
//!   "tier": "A" | "B" | "depends" | null,
//!   "m_low": NUMBER | null, "m_high": NUMBER | null,   lowest and highest M over every eta
//!   "eta_breakeven": BREAKEVEN | null,     closed-form breakeven eta* band
//!   "sites": [SITE, ...]                   Tier B and depends only; the most costly first
//! }
//! FIGURE = profile_energy's FIGURE (its schema, profile_energy::SCHEMA) of the inclusive counts
//! SITE = { "line": N, "text": STRING,       a lifted program's: its `.ll` line (0: no line)
//!          "rust": STRING | null,          a lifted line's Rust FILE:LINE (debug info)
//!          "kind": STRING, "counts": CLASSES,
//!          "cost": [ { "eta": NUMBER, "ratio": RANGE }, ... ],
//!          "share": NUMBER }               of the procedure's figure, high ends, lowest eta
//! CLASSES = { "forward": N, ... }          every class (profile::CLASSES)
//! ERASURE = { "line": N, "text": STRING, "rust": STRING | null, "rmir": N, "pisa": N }
//! BREAKEVEN = { "lo": ETA_STAR, "hi": ETA_STAR, "data_only_lo": ETA_STAR, "data_only_hi": ETA_STAR }
//! ETA_STAR = "always" | NUMBER | "never"
//! RANGE = [LOW, HIGH]
//! ```

use crate::analyze::{
    Analysis, Attribution, CostSite, Counts, ErasureSite, Tier, erasure_sites, estimate, sites,
    tier,
};
use crate::args::EnergyOpts;
use crate::profile::{CLASSES, Level};
use crate::profile_energy::{figure_json, gate, word};
use recant_energy::{Breakeven, Estimate, EtaBreakeven, Params, eta_breakeven_of};
use recant_syntax::render::string;

/// The schema's name and version.
pub const SCHEMA: &str = "recant-analyze/7";

/// How many cost sites the table shows per procedure.
const SHOWN: usize = 5;

/// One procedure's figures at one level.
pub struct ProcFigure {
    /// Its name.
    pub name: String,
    /// Its own and inclusive counts.
    pub own: Counts,
    /// With its callees.
    pub inclusive: Counts,
    /// The figure, or why there is none.
    pub figure: Result<Estimate, String>,
    /// Its cost sites (Tier B and depends).
    pub sites: Vec<CostSite>,
}

/// The figures of every procedure at one level.
pub fn procs(
    a: &Analysis,
    at: &Attribution,
    l: &Level,
    ps: &Params,
    e: &EnergyOpts,
) -> Vec<ProcFigure> {
    a.names
        .iter()
        .map(|(p, name)| {
            let own = at.own.get(p).copied().unwrap_or_default();
            let inclusive = at.inclusive.get(p).copied().unwrap_or_default();
            let given = e.given().filter(|_| p.is_none());
            let figure = match l.stopped {
                Some(s) => Err(format!(
                    "the run stopped ({}): a part of a run is not a measurement",
                    s.name()
                )),
                None => estimate(ps, &inclusive, given),
            };
            let sites = match &figure {
                Ok(f) if tier(f).is_some_and(|t| t.0 != Tier::A) => {
                    sites(at, &a.texts, *p, ps, (f.n_cmos, f.reference)).unwrap_or_default()
                }
                _ => Vec::new(),
            };
            ProcFigure {
                name: name.clone(),
                own,
                inclusive,
                figure,
                sites,
            }
        })
        .collect()
}

/// The two levels.
fn levels(a: &Analysis) -> [(&'static str, &'static str, &Attribution, &Level); 2] {
    [
        ("R-MIR", "rmir", &a.rmir, &a.profile.rmir),
        ("PISA-T", "pisa", &a.pisa, &a.profile.pisa),
    ]
}

/// Counts for people.
fn counts_text(cs: &Counts) -> String {
    let parts: Vec<String> = CLASSES
        .iter()
        .zip(cs)
        .filter(|(_, n)| **n > 0)
        .map(|((_, c), n)| format!("{c} {n}"))
        .collect();
    match parts.is_empty() {
        true => "no steps".to_string(),
        false => parts.join(", "),
    }
}

/// A site's share of its procedure's figure (high ends, lowest η).
fn share(s: &CostSite, f: &Estimate) -> f64 {
    s.cost.at[0].ratio.hi / f.at[0].ratio.hi
}

/// Where main's N_CMOS comes from: its JSON name and its text.
fn cmos(e: &EnergyOpts) -> (&'static str, &'static str) {
    match (&e.cmos_rv32, e.cmos_ops) {
        (Some(_), _) => ("measured", crate::profile_cmos::MEASURED),
        (None, Some(_)) => ("given", "given (--cmos-ops)"),
        (None, None) => ("forward", "its forward count"),
    }
}

/// The analysis as a table.
pub fn table(a: &Analysis, ps: &Params, file: &str, e: &EnergyOpts) -> String {
    let p = &a.profile;
    let what = crate::profile::heading(p);
    let erasures = erasure_sites(a);
    let mut o = format!(
        "analysis of {what}: {} ({}; {}; every figure; #23, #24)\nomitted from every figure: {}\nrules: crates/recant-cli/src/analyze.rs (attribution, the tier rule `tier` and the cost sites)\nmodel: crates/recant-energy/src/lib.rs; parameters: {file}; lines of {}\nN_CMOS of main: {}\n",
        word(ps),
        ps.calibration.name,
        gate(ps),
        ps.omitted.as_deref().unwrap_or("nothing stated"),
        a.lines_of,
        cmos(e).1
    );
    if erasures.is_empty() {
        o += "erasure sites: none (0 burn steps)\n";
    } else {
        o += "erasure sites:\n";
        for es in &erasures {
            o += &format!("  {}\n", erasure_text(a, es));
        }
    }
    for (label, _, at, l) in levels(a) {
        o += &format!("{label}: totals {}\n", counts_text(&l.classes));
        if !l.output.is_empty() {
            o += &format!("{label} output: {:?}\n", l.output);
        }
        for pf in procs(a, at, l, ps, e) {
            o += &format!(
                "  {}: own {}; inclusive {}\n",
                pf.name,
                counts_text(&pf.own),
                counts_text(&pf.inclusive)
            );
            let f = match &pf.figure {
                Ok(f) => f,
                Err(why) => {
                    o += &format!("    no figure: {why}\n");
                    continue;
                }
            };
            let ms: Vec<String> =
                f.at.iter()
                    .map(|x| {
                        let m = x
                            .ratio
                            .inverse()
                            .map_or("-".into(), |m| format!("{:.2}-{:.2}", m.lo, m.hi));
                        format!("eta {} M {m}", x.eta)
                    })
                    .collect();
            let t = tier(f).map_or("-".to_string(), |(t, lo, hi)| {
                format!("Tier {} (M {lo:.2}-{hi:.2})", t.name())
            });
            let carried: Vec<String> = f
                .carried_by
                .iter()
                .map(|c| format!("{} [{}]", c.name, c.tag.name()))
                .collect();
            let eta_star =
                eta_breakeven_of(ps, f).map_or_else(|_| "-".to_string(), EtaBreakeven::range_text);
            o += &format!(
                "    {t}, eta* {eta_star}, N_CMOS {}: {}  {}; carried by {}\n",
                f.n_cmos,
                ms.join("; "),
                recant_energy::label(ps, f),
                carried.join(", ")
            );
            for s in pf.sites.iter().take(SHOWN) {
                o += &format!("    {}\n", site_text(a, s, f));
            }
        }
    }
    o
}

/// Counts as a JSON object, every class.
fn counts_json(cs: &Counts) -> String {
    let items: Vec<String> = CLASSES
        .iter()
        .zip(cs)
        .map(|((_, n), c)| format!("{}:{c}", string(n)))
        .collect();
    format!("{{{}}}", items.join(","))
}

/// A number or null.
fn num(x: Option<f64>) -> String {
    x.map_or("null".to_string(), |x| x.to_string())
}

/// One procedure as JSON.
fn proc_json(a: &Analysis, pf: &ProcFigure, ps: &Params) -> String {
    let (fig, why) = match &pf.figure {
        Ok(f) => (figure_json(f, ps), "null".to_string()),
        Err(w) => ("null".to_string(), string(w)),
    };
    let t = pf.figure.as_ref().ok().and_then(tier);
    let sites: Vec<String> = match &pf.figure {
        Ok(f) => pf.sites.iter().map(|s| site_json(a, s, f)).collect(),
        Err(_) => Vec::new(),
    };
    let eb = pf
        .figure
        .as_ref()
        .ok()
        .and_then(|f| eta_breakeven_of(ps, f).ok())
        .map_or_else(|| "null".to_string(), breakeven_json);
    format!(
        "{{\"name\":{},\"own\":{},\"inclusive\":{},\"figure\":{fig},\"why_none\":{why},\"tier\":{},\"m_low\":{},\"m_high\":{},\"eta_breakeven\":{eb},\"sites\":[{}]}}",
        string(&pf.name),
        counts_json(&pf.own),
        counts_json(&pf.inclusive),
        t.map_or("null".to_string(), |t| string(t.0.name())),
        num(t.map(|t| t.1)),
        num(t.map(|t| t.2)),
        sites.join(",")
    )
}

/// One cost site of a procedure whose figure is `f`, for people.
pub(crate) fn site_text(a: &Analysis, s: &CostSite, f: &Estimate) -> String {
    let l = a.texts.get(&s.line);
    let text = l.map_or("", |l| l.text.as_str());
    let rust = l.and_then(|l| l.rust.as_deref());
    let rust = rust.map_or(String::new(), |r| format!(" ({r})"));
    let at = match s.line {
        0 => "site (no line)".to_string(),
        n => format!("site line {n}{rust} `{text}`"),
    };
    format!(
        "{at}: {} {:.0}% ({})",
        s.kind,
        100.0 * share(s, f),
        counts_text(&s.counts)
    )
}

/// One cost site of a procedure whose figure is `f`, as JSON (SITE).
pub(crate) fn site_json(a: &Analysis, s: &CostSite, f: &Estimate) -> String {
    let cost: Vec<String> = (s.cost.at.iter())
        .map(|x| {
            format!(
                "{{\"eta\":{},\"ratio\":[{},{}]}}",
                x.eta, x.ratio.lo, x.ratio.hi
            )
        })
        .collect();
    let l = a.texts.get(&s.line);
    let text = l.map_or("", |l| l.text.as_str());
    let rust = l
        .and_then(|l| l.rust.as_deref())
        .map_or("null".into(), string);
    format!(
        "{{\"line\":{},\"text\":{},\"rust\":{rust},\"kind\":{},\"counts\":{},\"cost\":[{}],\"share\":{}}}",
        s.line,
        string(text),
        string(s.kind),
        counts_json(&s.counts),
        cost.join(","),
        share(s, f)
    )
}

/// Format one erasure site for people.
pub(crate) fn erasure_text(a: &Analysis, es: &ErasureSite) -> String {
    let l = a.texts.get(&es.line);
    let text = l.map_or("", |l| l.text.as_str());
    let rust = l
        .and_then(|l| l.rust.as_deref())
        .map_or(String::new(), |r| format!(" ({r})"));
    let at = match es.line {
        0 => "line (no line)".to_string(),
        n => format!("line {n}{rust} `{text}`"),
    };
    format!("{at}: rmir {}, pisa {}", es.rmir, es.pisa)
}

/// One breakeven bound as JSON (`"always"`, number, or `"never"`).
fn eta_star_json(b: Breakeven) -> String {
    match b {
        Breakeven::Always => string("always"),
        Breakeven::At(e) => e.to_string(),
        Breakeven::Never => string("never"),
    }
}

/// An [`EtaBreakeven`] band as JSON.
pub(crate) fn breakeven_json(b: EtaBreakeven) -> String {
    format!(
        "{{\"lo\":{},\"hi\":{},\"data_only_lo\":{},\"data_only_hi\":{}}}",
        eta_star_json(b.lo),
        eta_star_json(b.hi),
        eta_star_json(b.data_only_lo),
        eta_star_json(b.data_only_hi),
    )
}

/// One erasure site as JSON (ERASURE).
pub(crate) fn erasure_json(a: &Analysis, es: &ErasureSite) -> String {
    let l = a.texts.get(&es.line);
    let text = l.map_or("", |l| l.text.as_str());
    let rust = (l.and_then(|l| l.rust.as_deref())).map_or("null".into(), string);
    format!(
        "{{\"line\":{},\"text\":{},\"rust\":{rust},\"rmir\":{},\"pisa\":{}}}",
        es.line,
        string(text),
        es.rmir,
        es.pisa
    )
}

/// The erasure sites array as JSON.
fn erasures_json(a: &Analysis) -> String {
    let items: Vec<String> = (erasure_sites(a).iter())
        .map(|es| erasure_json(a, es))
        .collect();
    format!("[{}]", items.join(","))
}

/// The analysis as one JSON object (the module doc's schema), with no
/// thermodynamic-loss gate (`"deny": null`).
pub fn json(a: &Analysis, ps: &Params, file: &str, e: &EnergyOpts) -> String {
    json_with(a, ps, file, e, "null")
}

/// [`json`] with `deny`, the gate's DENY object or `null`.
pub(crate) fn json_with(
    a: &Analysis,
    ps: &Params,
    file: &str,
    e: &EnergyOpts,
    deny: &str,
) -> String {
    let p = &a.profile;
    let lv: Vec<String> = levels(a)
        .iter()
        .map(|(_, key, at, l)| {
            let procs: Vec<String> = procs(a, at, l, ps, e)
                .iter()
                .map(|pf| proc_json(a, pf, ps))
                .collect();
            format!(
                "{}:{{\"totals\":{},\"stopped\":{}{},\"procs\":[\n{}]}}",
                string(key),
                counts_json(&l.classes),
                l.stopped.map_or("null".to_string(), |s| string(s.name())),
                crate::profile_json::output_field(l),
                procs.join(",\n")
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"calibration\":{},\"set\":{},\"gate\":{},\"omitted\":{},\"file\":{},\"lift\":{},\"opt\":{},\"params\":{},\"cmos\":{},\"lines_of\":{},\"erasure_sites\":{},\"deny\":{deny},\n\"levels\":{{\n{}}}}}\n",
        string(SCHEMA),
        string(word(ps)),
        string(&ps.calibration.name),
        string(&gate(ps)[5..]),
        ps.omitted.as_deref().map_or("null".to_string(), string),
        string(&p.file),
        p.lift.as_deref().map_or("null".to_string(), string),
        crate::profile_opt::json(p.opt.as_ref()),
        string(file),
        string(cmos(e).0),
        string(&a.lines_of),
        erasures_json(a),
        lv.join(",\n")
    )
}

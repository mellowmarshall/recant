//! The self-contained HTML page: the eight views' SVGs inline, one style
//! sheet, no script and no external URL. The markup is also well-formed
//! XML after its doctype (every element closed, void elements
//! self-closed), so one parser checks the page and the SVGs.

use recant_energy::{CALIBRATED, UNCALIBRATED};

use crate::markup::Doc;
use crate::palette::style;
use crate::report::Report;
use crate::spice_records::{README_PATH, RESTART_PATH};
use crate::{
    ballast_view, charge_view, clock_view, energy_view, spice_view, sweep_view, tank_view, tid_view,
};

const PAGE_CSS: &str = concat!(
    "body.viz{margin:0;padding:24px 16px;background:#f9f9f9;color:var(--ink);",
    "font:14px/1.5 system-ui,-apple-system,\"Segoe UI\",sans-serif}\n",
    "@media (prefers-color-scheme: dark){body.viz{background:#0b0b0b}}\n",
    "body.viz main{max-width:920px;margin:0 auto}\n",
    "body.viz h1{font-size:22px;margin:0 0 4px}\n",
    "body.viz h2{font-size:17px;margin:32px 0 8px}\n",
    "body.viz p{color:var(--ink2);margin:4px 0 12px}\n",
    "body.viz figure{margin:0 0 20px}\n",
    "body.viz svg{display:block;max-width:100%;height:auto}\n",
    "body.viz .flag{color:var(--flag);font-weight:700}\n",
);

fn section(doc: &mut Doc, id: &str, heading: &str, note: &str) {
    doc.open("section", &[("id", &id)]);
    doc.nl();
    doc.text_el("h2", &[], heading);
    doc.text_el("p", &[], note);
    doc.nl();
}

/// The UNCALIBRATED note under a section heading.
fn flag(doc: &mut Doc, word: &str, text: &str) {
    doc.open("p", &[("class", &"flag"), ("data-calibration", &word)]);
    doc.text(&format!("⚠ {word}: {text}"));
    doc.close();
    doc.nl();
}

/// A section's calibration: the one word when every set says it, else
/// each set's own word; and the sets that are not calibrated.
fn words(sets: &[(&str, bool)]) -> (String, Vec<String>) {
    let word = |c: bool| if c { CALIBRATED } else { UNCALIBRATED };
    let open: Vec<String> = sets.iter().filter(|s| !s.1).map(|s| s.0.into()).collect();
    let head = match (sets.is_empty(), open.len()) {
        (true, _) => UNCALIBRATED.to_string(),
        (false, 0) => CALIBRATED.to_string(),
        (false, n) if n == sets.len() => UNCALIBRATED.to_string(),
        _ => sets
            .iter()
            .map(|(n, c)| format!("{n} {}", word(*c)))
            .collect::<Vec<_>>()
            .join("; "),
    };
    (head, open)
}

/// The UNCALIBRATED note of a section whose sets `open` are not
/// calibrated, if any.
fn open_flag(doc: &mut Doc, open: &[String], what: &str) {
    if !open.is_empty() {
        flag(
            doc,
            UNCALIBRATED,
            &format!(
                "{what} {} come from stage-2 sets that are not calibrated (#23's gate open at their pick). They are not calibrated energies; each figure carries its own set's label.",
                open.join(", ")
            ),
        );
    }
}

fn figure(doc: &mut Doc, svg: &str) {
    doc.open("figure", &[]);
    doc.raw(svg);
    doc.close();
    doc.nl();
}

/// The page of `r`; refused when a view refuses its data.
pub fn html(r: &Report) -> Result<String, String> {
    let mut doc = Doc::new();
    doc.raw("<!DOCTYPE html>\n");
    doc.open("html", &[("lang", &"en")]);
    doc.open("head", &[]);
    doc.leaf("meta", &[("charset", &"utf-8")]);
    doc.leaf(
        "meta",
        &[
            ("name", &"viewport"),
            ("content", &"width=device-width, initial-scale=1"),
        ],
    );
    doc.text_el("title", &[], "Recant engine views");
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(PAGE_CSS);
    doc.close();
    doc.close();
    doc.nl();
    doc.open("body", &[("class", &"viz")]);
    doc.open("main", &[]);
    doc.text_el("h1", &[], "Recant engine views");
    doc.text_el(
        "p",
        &[],
        "Rendered by recant-viz from the analytic model (recant-sim), the engine model (recant-engine), real compiled programs on the PISA-T emulator (recant-emu) and committed SPICE records (recant-spice): every plotted point carries its exact source value in data-source.",
    );
    doc.nl();
    section(
        &mut doc,
        "clock",
        "1 · Power clock",
        "The 8 phases of the S2LAL power clock as the flat-top wave of recant_sim::waveform::flat_top.",
    );
    figure(&mut doc, &clock_view::svg(&r.clock));
    doc.close();
    section(
        &mut doc,
        "tank",
        "2 · Tank-load trace per kernel (Gated)",
        &format!(
            "recant_engine::tank_trace::rows of each report kernel in Gated mode (Clocked is flat); the first {} cycles of each run.",
            r.options.window
        ),
    );
    for p in r.panels() {
        figure(&mut doc, &tank_view::svg(&p)?);
    }
    doc.close();
    let sets: Vec<(&str, bool)> = r
        .energy
        .iter()
        .map(|c| (c.set.as_str(), c.calibrated))
        .collect();
    let (word, open) = words(&sets);
    section(
        &mut doc,
        "energy",
        &format!("3 · Energy against Baseline A ({word})"),
        "The engine's characterized 2LAL ledger per run against Baseline A's measured energy, at each stage-2 pick.",
    );
    open_flag(&mut doc, &open, "the figures of");
    for c in &r.energy {
        let assumed = format!("{}: {}; [I]: {}", c.set, c.label, c.assumed.join(", "));
        doc.text_el(
            "p",
            &[("data-set", &c.set), ("data-assumed", &"I")],
            &assumed,
        );
        doc.nl();
        figure(&mut doc, &energy_view::svg(c)?);
    }
    doc.close();
    let sets: Vec<(&str, bool)> = r
        .sweep
        .points
        .iter()
        .map(|p| (p.set.as_str(), p.calibrated))
        .collect();
    let (word, open) = words(&sets);
    section(
        &mut doc,
        "sweep",
        &format!("4 · Operating-point sweep against Baseline A ({word})"),
        "The same ledger at every stage-2 pick on a log clock axis, against Baseline A's measured energy per run at its own clock; one figure per Baseline A row.",
    );
    open_flag(&mut doc, &open, "the engine points of");
    for i in 0..r.sweep.tracks.len() {
        figure(&mut doc, &sweep_view::svg(&r.sweep, i)?);
    }
    doc.close();
    section(
        &mut doc,
        "tid",
        &format!("5 · ASAP7 TID conduction sweep ({UNCALIBRATED})"),
        "Conduction margin V_dd − 2·(max|V_t| + Δ|V_t|) of each ASAP7 flavor against its TID threshold shift, from the committed #16 thresholds (recant_energy::scenario::asap7_tid_sweeps, recant_sim::scenario::tid_conduction_sweep), at each supply of the #40 scenario report. No SPICE run.",
    );
    flag(
        &mut doc,
        UNCALIBRATED,
        &format!(
            "the TID shift is swept, not simulated, and no criterion of #23's gate covers it, so the #40 scenario report labels this sweep {UNCALIBRATED} at every pick."
        ),
    );
    for t in &r.tid {
        figure(&mut doc, &tid_view::svg(t)?);
    }
    doc.close();
    section(
        &mut doc,
        "ballast",
        "6 · Constant-capacitance tank per kernel (Gated)",
        &format!(
            "recant_sim::ballast::ballast_trace, on the tank that recant_sim::ballast::tank_for sizes to each run's peak data load, overlaid on recant_engine::tank_trace::rows: data capacitance, ballast capacitance and the flat total load; the first {} cycles of each run.",
            r.options.window
        ),
    );
    for p in r.panels() {
        figure(&mut doc, &ballast_view::svg(&p)?);
    }
    doc.close();
    section(
        &mut doc,
        "charge",
        "7 · Register charge-state map (PISA-T emulator)",
        "Each committed program compiled by recant-syntax, recant-mir and recant-backend and run on recant-emu from its first run line, then back from the forward end: per register and step, word 0, live, parked at the peak (PARK) or parked NullZero (PARKZ), read from the emulator's machine. A column shows a park if it lasts one step, else the state held longest.",
    );
    for c in &r.charge {
        figure(&mut doc, &charge_view::svg(c, r.options.columns)?);
    }
    doc.close();
    section(
        &mut doc,
        "spice",
        "8 · SPICE verification records",
        &format!(
            "Committed ngspice records, read from their files: Criterion 4's 2LAL domain stop and restart runs ({RESTART_PATH}) and the Gate 3c Law (b) c1536 outcome ({README_PATH})."
        ),
    );
    figure(&mut doc, &spice_view::restart_svg(&r.restart)?);
    figure(&mut doc, &spice_view::gate3c_svg(&r.gate3c)?);
    Ok(doc.finish() + "\n")
}

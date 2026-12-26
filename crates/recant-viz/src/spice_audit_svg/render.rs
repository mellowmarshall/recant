//! Standalone deterministic SVG audit card renderer for [`super::SpiceAuditSpec`].

use recant_spice::audit::AuditReport;

use super::{
    ALL_VIOLATION_KINDS, AuditSeverity, MAX_RENDERED_SIGNALS, MAX_RENDERED_VIOLATIONS,
    SpiceAuditSpec, SpiceAuditSvgError, severity_counts, signal_balanced,
};
use crate::chart::{self, Frame};
use crate::markup::{Doc, Px, exact};
use crate::palette::style;
use crate::scale::Linear;

/// Extra CSS rules layered on `palette::style()` for SPICE audit cards.
pub const SPICE_AUDIT_SVG_CSS: &str = concat!(
    ".viz .audit-card{fill:var(--q0);fill-opacity:.35;stroke:var(--grid);stroke-width:1}\n",
    ".viz .audit-pass-bg{fill:#dafbe1;stroke:#1a7f37;stroke-width:1.6}\n",
    ".viz .audit-pass-txt{font:700 11.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#1a7f37}\n",
    ".viz .audit-fail-bg{fill:#ffebe9;stroke:#cf222e;stroke-width:1.6}\n",
    ".viz .audit-fail-txt{font:700 11.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#cf222e}\n",
    ".viz .sec-hdr{font:700 12.5px system-ui,-apple-system,sans-serif;fill:var(--ink)}\n",
    ".viz .mono{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .mono-ink{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .sev-crit{fill:#cf222e}\n",
    ".viz .sev-high{fill:#d29922}\n",
    ".viz .sev-sym{fill:#8250df}\n",
    ".viz .bar-s0{fill:var(--s0)}\n",
    ".viz .bar-s1{fill:var(--s2)}\n",
    ".viz .bar-imbal{fill:var(--flag)}\n",
    ".viz .bal-ok{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#1a7f37}\n",
    ".viz .bal-bad{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#cf222e}\n",
);

fn draw_violation_chart(doc: &mut Doc, report: &AuditReport, top_y: f64) {
    let f = Frame {
        w: 440.0,
        h: top_y + 216.0,
        left: 164.0,
        right: 24.0,
        top: top_y + 22.0,
        bottom: 18.0,
    };
    doc.text_el(
        "text",
        &[("class", &"sec-hdr"), ("x", &Px(24.0)), ("y", &Px(top_y))],
        "Violation Breakdown by Rule Category",
    );
    let max_count = ALL_VIOLATION_KINDS
        .iter()
        .map(|(k, _, _)| report.count_kind(*k))
        .max()
        .unwrap_or(0)
        .max(1);
    let x = Linear::zero_to(max_count as f64, f.x0(), f.x1());
    let row_h = 22.0;
    doc.open("g", &[("class", &"violation-bars")]);
    for (idx, &(kind, key, label)) in ALL_VIOLATION_KINDS.iter().enumerate() {
        let count = report.count_kind(kind);
        let y = f.y1() + idx as f64 * row_h;
        doc.text_el(
            "text",
            &[
                ("class", &"mono"),
                ("x", &Px(f.x0() - 8.0)),
                ("y", &Px(y + 13.0)),
                ("text-anchor", &"end"),
            ],
            label,
        );
        let bar_w = (x.at(count as f64) - f.x0()).max(if count > 0 { 4.0 } else { 0.0 });
        let cls = AuditSeverity::of(kind).css_class();
        let tip = format!("{label}: {count}");
        chart::datum(
            doc,
            "rect",
            &[
                ("class", &cls),
                ("x", &Px(f.x0())),
                ("y", &Px(y + 3.0)),
                ("width", &Px(bar_w)),
                ("height", &Px(13.0)),
                ("rx", &"2"),
            ],
            key,
            idx,
            count as f64,
            &tip,
        );
        doc.text_el(
            "text",
            &[
                ("class", &"mono-ink"),
                ("x", &Px(f.x0() + bar_w + 6.0)),
                ("y", &Px(y + 13.0)),
            ],
            &count.to_string(),
        );
    }
    doc.close();
    doc.nl();
}

fn draw_balance_chart(doc: &mut Doc, report: &AuditReport, top_y: f64) {
    let x0 = 480.0;
    let bar_x = 574.0;
    let bar_max_w = 228.0;
    doc.text_el(
        "text",
        &[("class", &"sec-hdr"), ("x", &Px(x0)), ("y", &Px(top_y))],
        "Dual-Rail Structural Balance (Symbol 0 vs Symbol 1 FETs)",
    );
    let shown = report.dual_rail.len().min(MAX_RENDERED_SIGNALS);
    if shown == 0 {
        doc.text_el(
            "text",
            &[("class", &"mono"), ("x", &Px(x0)), ("y", &Px(top_y + 24.0))],
            "No dual-rail signal pairs present (balance disabled or single-rail cell).",
        );
        return;
    }
    let max_fets = report.dual_rail[..shown]
        .iter()
        .flat_map(|d| [d.symbol0_fets, d.symbol1_fets])
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let row_h = 26.0;
    doc.open("g", &[("class", &"dual-rail-bars")]);
    for (idx, sig) in report.dual_rail[..shown].iter().enumerate() {
        let y = top_y + 18.0 + idx as f64 * row_h;
        let ok = signal_balanced(sig);
        doc.text_el(
            "text",
            &[
                ("class", &"mono-ink"),
                ("x", &Px(bar_x - 8.0)),
                ("y", &Px(y + 13.0)),
                ("text-anchor", &"end"),
            ],
            &sig.base,
        );
        let w0 = (sig.symbol0_fets as f64 / max_fets * bar_max_w).max(2.0);
        let w1 = (sig.symbol1_fets as f64 / max_fets * bar_max_w).max(2.0);
        let c1 = if ok { "bar-s1" } else { "bar-imbal" };
        let tip0 = format!(
            "{} sym0: {} FETs ({} fins)",
            sig.base, sig.symbol0_fets, sig.symbol0_total_fins
        );
        let tip1 = format!(
            "{} sym1: {} FETs ({} fins), quad_balanced={}",
            sig.base, sig.symbol1_fets, sig.symbol1_total_fins, sig.quad_balanced
        );
        chart::datum(
            doc,
            "rect",
            &[
                ("class", &"bar-s0"),
                ("x", &Px(bar_x)),
                ("y", &Px(y + 2.0)),
                ("width", &Px(w0)),
                ("height", &Px(8.0)),
                ("rx", &"2"),
            ],
            "dual_rail_sym0_fets",
            idx,
            sig.symbol0_fets as f64,
            &tip0,
        );
        chart::datum(
            doc,
            "rect",
            &[
                ("class", &c1),
                ("x", &Px(bar_x)),
                ("y", &Px(y + 12.0)),
                ("width", &Px(w1)),
                ("height", &Px(8.0)),
                ("rx", &"2"),
            ],
            "dual_rail_sym1_fets",
            idx,
            sig.symbol1_fets as f64,
            &tip1,
        );
        let (lbl_cls, badge) = if ok {
            (
                "bal-ok",
                format!("{}/{} OK", sig.symbol0_fets, sig.symbol1_fets),
            )
        } else {
            (
                "bal-bad",
                format!("{}/{} Δ", sig.symbol0_fets, sig.symbol1_fets),
            )
        };
        doc.text_el(
            "text",
            &[
                ("class", &lbl_cls),
                ("x", &Px(bar_x + bar_max_w + 12.0)),
                ("y", &Px(y + 14.0)),
            ],
            &badge,
        );
    }
    doc.close();
    doc.nl();
}

/// Render a validated [`SpiceAuditSpec`] as a standalone well-formed XML SVG audit card.
pub fn render_spice_audit_svg(spec: &SpiceAuditSpec) -> Result<String, SpiceAuditSvgError> {
    spec.validate()?;
    let r = &spec.report;
    let clean = r.is_clean();
    let (crit, high, sym) = severity_counts(r);
    let shown_viols = r.violations.len().min(MAX_RENDERED_VIOLATIONS);
    let shown_sigs = r.dual_rail.len().min(MAX_RENDERED_SIGNALS);
    let chart_top = 132.0;
    let left_bottom = chart_top + 216.0;
    let right_bottom = chart_top + 24.0 + shown_sigs.max(2) as f64 * 26.0;
    let table_top = left_bottom.max(right_bottom) + 28.0;
    let table_h = 34.0 + shown_viols.max(1) as f64 * 20.0 + 24.0;
    let canvas_w = 940.0;
    let canvas_h = table_top + table_h;

    let mut doc = Doc::new();
    let w = Px(canvas_w);
    let h = Px(canvas_h);
    let vb = format_args!("0 0 {w} {h}");
    let verdict = if clean { "PASS" } else { "FAIL" };
    let v_count = r.violations.len();
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz spice-audit"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("role", &"img"),
            ("data-view", &"spice-audit"),
            ("data-verdict", &verdict),
            ("data-violations", &v_count),
            ("data-transistors", &r.transistor_count),
            ("data-nodes", &r.node_count),
            ("data-family", &spec.family_label),
        ],
    );
    doc.text_el("title", &[], &spec.title);
    doc.text_el(
        "desc",
        &[],
        &format!(
            "SPICE structural audit card for {} ({}): {} ({} violations, {} transistors, {} nodes).",
            spec.title, spec.family_label, verdict, v_count, r.transistor_count, r.node_count
        ),
    );
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(SPICE_AUDIT_SVG_CSS);
    doc.close();
    doc.leaf(
        "rect",
        &[
            ("class", &"bg"),
            ("width", &w),
            ("height", &h),
            ("rx", &"6"),
        ],
    );
    doc.nl();

    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &Px(24.0)), ("y", &Px(30.0))],
        &spec.title,
    );
    let sub_name = r.subcircuit.as_deref().unwrap_or("top-level deck");
    doc.text_el(
        "text",
        &[("class", &"mono"), ("x", &Px(24.0)), ("y", &Px(48.0))],
        &format!(
            "family={} · scope={} · critical={} · high={} · symmetry={}",
            spec.family_label, sub_name, crit, high, sym
        ),
    );

    let (badge_bg, badge_txt, badge_lbl) = if clean {
        (
            "audit-pass-bg",
            "audit-pass-txt",
            "AUDIT PASS · 0 VIOLATIONS".to_string(),
        )
    } else {
        (
            "audit-fail-bg",
            "audit-fail-txt",
            format!("AUDIT FAIL · {v_count} VIOLATIONS"),
        )
    };
    doc.open(
        "g",
        &[("class", &"verdict-badge"), ("data-verdict", &verdict)],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &badge_bg),
            ("x", &Px(canvas_w - 254.0)),
            ("y", &Px(16.0)),
            ("width", &Px(230.0)),
            ("height", &Px(30.0)),
            ("rx", &"15"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &badge_txt),
            ("x", &Px(canvas_w - 139.0)),
            ("y", &Px(35.0)),
            ("text-anchor", &"middle"),
        ],
        &badge_lbl,
    );
    doc.close();

    let cards = [
        (
            "Transistors",
            format!(
                "{} ({}N/{}P)",
                r.transistor_count, r.nmos_count, r.pmos_count
            ),
            r.transistor_count as f64,
            "transistors",
        ),
        (
            "Distinct Nodes",
            r.node_count.to_string(),
            r.node_count as f64,
            "nodes",
        ),
        (
            "Dual-Rail Pairs",
            r.dual_rail.len().to_string(),
            r.dual_rail.len() as f64,
            "dual_rail_pairs",
        ),
        (
            "Violations",
            v_count.to_string(),
            v_count as f64,
            "violations",
        ),
    ];
    let card_w = (canvas_w - 48.0 - 36.0) / 4.0;
    doc.open("g", &[("class", &"summary-cards")]);
    for (i, (lbl, val, num, key)) in cards.iter().enumerate() {
        let cx = 24.0 + i as f64 * (card_w + 12.0);
        doc.leaf(
            "rect",
            &[
                ("class", &"audit-card"),
                ("x", &Px(cx)),
                ("y", &Px(62.0)),
                ("width", &Px(card_w)),
                ("height", &Px(46.0)),
                ("rx", &"6"),
            ],
        );
        doc.text_el(
            "text",
            &[("class", &"mono"), ("x", &Px(cx + 10.0)), ("y", &Px(79.0))],
            lbl,
        );
        let src = exact(*num);
        doc.text_el(
            "text",
            &[
                ("class", &"mono-ink"),
                ("x", &Px(cx + 10.0)),
                ("y", &Px(98.0)),
                ("data-series", key),
                ("data-index", &0),
                ("data-source", &src),
            ],
            val,
        );
    }
    doc.close();
    doc.nl();

    draw_violation_chart(&mut doc, r, chart_top);
    draw_balance_chart(&mut doc, r, chart_top);

    doc.text_el(
        "text",
        &[
            ("class", &"sec-hdr"),
            ("x", &Px(24.0)),
            ("y", &Px(table_top)),
        ],
        &format!("Audit Findings ({shown_viols} shown of {v_count} total)"),
    );
    doc.open("g", &[("class", &"violation-list")]);
    if r.violations.is_empty() {
        doc.text_el(
            "text",
            &[
                ("class", &"bal-ok"),
                ("x", &Px(24.0)),
                ("y", &Px(table_top + 22.0)),
            ],
            "Zero structural, rail, PDK, or dual-rail symmetry violations detected.",
        );
    } else {
        for (i, v) in r.violations[..shown_viols].iter().enumerate() {
            let sev = AuditSeverity::of(v.kind).as_str();
            let line = format!("[{sev}] {:?} ({}) — {}", v.kind, v.subject, v.detail);
            doc.text_el(
                "text",
                &[
                    ("class", &"mono"),
                    ("data-violation-index", &i),
                    ("data-severity", &sev),
                    ("x", &Px(24.0)),
                    ("y", &Px(table_top + 22.0 + i as f64 * 20.0)),
                ],
                &line,
            );
        }
    }
    doc.close();
    doc.nl();
    Ok(doc.finish())
}

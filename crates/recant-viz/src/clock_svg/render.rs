//! Standalone deterministic SVG renderer for 4-phase 2LAL and 8-phase S2LAL
//! resonant power-clock timing diagrams and tank charge-recovery overlays.

use super::tank_panel::draw_tank_overlay;
use super::{ClockSvgError, ClockTimelineData};
use crate::chart::{self, Frame, Mark};
use crate::markup::{Doc, Px};
use crate::palette::style;
use crate::scale::{Linear, Tick};

/// Extra CSS rules layered on `palette::style()` for clock timing and tank overlays.
pub const CLOCK_SVG_CSS: &str = concat!(
    ".viz .prov-uncal-bg{fill:#fff8c5;stroke:#d29922;stroke-width:1.6}\n",
    ".viz .prov-uncal-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#9a6700}\n",
    ".viz .prov-cal-bg{fill:#dafbe1;stroke:#1a7f37;stroke-width:1.6}\n",
    ".viz .prov-cal-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#1a7f37}\n",
    ".viz .win-eval{fill:#257de0;fill-opacity:.11}\n",
    ".viz .win-hold{fill:#00b894;fill-opacity:.13}\n",
    ".viz .win-recover{fill:#f47230;fill-opacity:.11}\n",
    ".viz .win-idle{fill:#6e7781;fill-opacity:.07}\n",
    ".viz .win-lbl{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .panel-title{font:700 12.5px system-ui,-apple-system,sans-serif;fill:var(--ink)}\n",
    ".viz .mono{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .floor-line{stroke:var(--flag);stroke-width:1.4;stroke-dasharray:5 3;fill:none}\n",
    ".viz .loss-area{fill:var(--s1);fill-opacity:.14;stroke:var(--s1);stroke-width:1.8}\n",
    ".viz .lock-bad{fill:var(--flag);stroke:var(--surface);stroke-width:1}\n",
);

pub(super) const CANVAS_W: f64 = 960.0;
pub(super) const CANVAS_H: f64 = 690.0;

const WAVE_FRAME: Frame = Frame {
    w: CANVAS_W,
    h: 360.0,
    left: 72.0,
    right: 36.0,
    top: 132.0,
    bottom: 46.0,
};

fn draw_provenance_banner(doc: &mut Doc, data: &ClockTimelineData) {
    let prov = &data.spec.provenance;
    let tag = prov.banner_tag();
    let (bg_cls, txt_cls, state) = if prov.is_calibrated() {
        ("prov-cal-bg", "prov-cal-txt", "calibrated")
    } else {
        ("prov-uncal-bg", "prov-uncal-txt", "uncalibrated")
    };
    doc.open(
        "g",
        &[("class", &"provenance-banner"), ("data-provenance", &state)],
    );
    doc.leaf(
        "rect",
        &[
            ("class", &bg_cls),
            ("x", &Px(24.0)),
            ("y", &Px(44.0)),
            ("width", &Px(CANVAS_W - 48.0)),
            ("height", &Px(30.0)),
            ("rx", &"5"),
        ],
    );
    doc.text_el(
        "text",
        &[("class", &txt_cls), ("x", &Px(36.0)), ("y", &Px(63.0))],
        &tag,
    );
    doc.text_el(
        "text",
        &[("class", &"mono"), ("x", &Px(286.0)), ("y", &Px(63.0))],
        prov.source(),
    );
    doc.close();
    doc.nl();
}

fn draw_waveform_panel(doc: &mut Doc, data: &ClockTimelineData) {
    let f = WAVE_FRAME;
    let period = data.spec.protocol.phase_count() as f64;
    let x = Linear {
        d0: 0.0,
        d1: period,
        r0: f.x0(),
        r1: f.x1(),
    };
    let y = Linear {
        d0: 0.0,
        d1: data.spec.config.vdd_v,
        r0: f.y0(),
        r1: f.y1(),
    };

    let proxy_note = if data.spec.shape == super::ClockWaveShape::Trapezoidal {
        " (flat-top tank proxy)"
    } else {
        ""
    };
    doc.text_el(
        "text",
        &[
            ("class", &"panel-title"),
            ("x", &Px(f.x0())),
            ("y", &Px(96.0)),
        ],
        &format!(
            "{} · {} · Vdd = {:.2} V · 5° droop = {:.4}% · slope = {:.4}{proxy_note}",
            data.spec.protocol.label(),
            data.spec.shape.label(),
            data.spec.config.vdd_v,
            data.reference_droop_5deg * 100.0,
            data.slope_ratio
        ),
    );

    let items: Vec<(usize, &str, Mark)> = data
        .phases
        .iter()
        .map(|p| (p.index, p.name.as_str(), Mark::Dot))
        .collect();
    chart::legend(doc, f.x0(), 114.0, &items);

    doc.open("g", &[("class", &"phase-windows")]);
    for w in &data.windows {
        let wx0 = x.at(w.tick_start);
        let wx1 = x.at(w.tick_end);
        let wkind = w.kind.as_str();
        let cls = w.kind.css_class();
        doc.leaf(
            "rect",
            &[
                ("class", &cls),
                ("data-window", &wkind),
                ("x", &Px(wx0)),
                ("y", &Px(f.y1())),
                ("width", &Px((wx1 - wx0).max(0.0))),
                ("height", &Px(f.y0() - f.y1())),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("class", &"win-lbl"),
                ("x", &Px((wx0 + wx1) * 0.5)),
                ("y", &Px(f.y1() + 14.0)),
                ("text-anchor", &"middle"),
            ],
            w.kind.badge_label(),
        );
    }
    doc.close();
    doc.nl();

    chart::y_axis(doc, &f, &y.ticks(4), "rail voltage (V)");
    let xt: Vec<Tick> = (0..=data.spec.protocol.phase_count())
        .map(|t| (x.at(t as f64), format!("t{t}")))
        .collect();
    chart::x_axis(
        doc,
        &f,
        &xt,
        "clock cycle ticks (reference φ0 windows shaded)",
    );

    for ph in &data.phases {
        let pts: Vec<(f64, f64)> = data
            .ticks
            .iter()
            .zip(&ph.volts)
            .map(|(&t, &v)| (x.at(t), y.at(v)))
            .collect();
        doc.open("g", &[("data-series", &ph.name)]);
        chart::polyline(doc, ph.index, &pts);
        let stride = (data.ticks.len() / 16).max(1);
        let cls = format!("m{}", ph.index);
        for (j, (&v, &(cx, cy))) in ph.volts.iter().zip(&pts).enumerate() {
            if j % stride != 0 && j + 1 != ph.volts.len() {
                continue;
            }
            let tip = format!("{} tick {:.2}: {:.4} V", ph.name, data.ticks[j], v);
            chart::datum(
                doc,
                "circle",
                &[
                    ("class", &cls),
                    ("cx", &Px(cx)),
                    ("cy", &Px(cy)),
                    ("r", &"2.3"),
                ],
                &ph.name,
                j,
                v,
                &tip,
            );
        }
        doc.close();
    }
    doc.nl();
}

/// Render an evaluated [`ClockTimelineData`] as a standalone well-formed XML SVG.
pub fn render_clock_svg(data: &ClockTimelineData) -> Result<String, ClockSvgError> {
    data.validate()?;
    let mut doc = Doc::new();
    let w = Px(CANVAS_W);
    let h = Px(CANVAS_H);
    let vb = format_args!("0 0 {w} {h}");
    let proto = data.spec.protocol.as_str();
    let shape = data.spec.shape.as_str();
    let prov_tag = data.spec.provenance.banner_tag();
    let phase_count = data.spec.protocol.phase_count();
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz clock-timing"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("role", &"img"),
            ("data-view", &"clock-timing"),
            ("data-protocol", &proto),
            ("data-shape", &shape),
            ("data-phases", &phase_count),
            ("data-provenance", &prov_tag),
        ],
    );
    doc.text_el("title", &[], &data.spec.title);
    doc.text_el(
        "desc",
        &[],
        &format!(
            "{} {} resonant power-clock timing diagram with evaluation, hold/park-at-peak, recovery, and idle windows plus tank charge-recovery overlay ({}).",
            data.spec.protocol.label(),
            data.spec.shape.label(),
            prov_tag
        ),
    );
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(CLOCK_SVG_CSS);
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
        &data.spec.title,
    );
    draw_provenance_banner(&mut doc, data);
    draw_waveform_panel(&mut doc, data);
    draw_tank_overlay(&mut doc, data);
    Ok(doc.finish())
}

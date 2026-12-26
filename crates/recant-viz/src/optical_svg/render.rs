#![doc = "Pure-XML deterministic SVG renderer for photonic Clements MZI meshes."]

use super::WaveguideRole;
use super::cells::{draw_absorbers, draw_crossings, draw_mzi};
use super::layout::{ColumnGeom, LEFT_MARGIN, OpticalMeshLayout, RAIL_PAIR_GAP, TOP_HEADER};
use crate::markup::{Doc, Px, exact};
use crate::palette::style;

#[doc = "Extra CSS rules for photonic Clements MZI SVGs, layered on `palette::style()`."]
pub const OPTICAL_SVG_CSS: &str = concat!(
    ".viz .mzi-col-band{fill:var(--q0);fill-opacity:.38;stroke:var(--grid);stroke-width:.8}\n",
    ".viz .mzi-col-lbl{font:600 10px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .mzi-col-cross{font:600 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--s1)}\n",
    ".viz .wg-anc-band{fill:var(--s6);fill-opacity:.07}\n",
    ".viz .wg-data{stroke:var(--s0);stroke-width:2;fill:none}\n",
    ".viz .wg-ancilla{stroke:var(--s6);stroke-width:1.8;stroke-dasharray:5 3;fill:none}\n",
    ".viz .wg-lbl{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .wg-lbl-anc{font:10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--s6)}\n",
    ".viz .mzi-box{fill:var(--surface);stroke-width:1.7}\n",
    ".viz .mzi-not{stroke:var(--s0)}\n",
    ".viz .mzi-swap{stroke:var(--s1)}\n",
    ".viz .mzi-cnot{stroke:var(--s2)}\n",
    ".viz .mzi-fredkin{stroke:var(--s3)}\n",
    ".viz .mzi-toffoli{stroke:var(--s4)}\n",
    ".viz .mzi-coupler{stroke:var(--ink2);stroke-width:1;opacity:.45;fill:none}\n",
    ".viz .mzi-swap-route{stroke:var(--s1);stroke-width:1.6;stroke-dasharray:4 2;fill:none}\n",
    ".viz .mzi-ctrl-line{stroke:var(--ink);stroke-width:1.3;stroke-dasharray:3 2;fill:none}\n",
    ".viz .mzi-ctrl-dot{fill:var(--ink);stroke:var(--surface);stroke-width:1.2}\n",
    ".viz .mzi-cross-x{stroke:var(--s1);stroke-width:1.6;fill:none}\n",
    ".viz .mzi-title{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".viz .mzi-phase{font:9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".viz .mzi-oeo-box{fill:var(--surface);stroke:var(--flag);stroke-width:2;stroke-dasharray:4 2}\n",
    ".viz .mzi-oeo-txt{font:700 10px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--flag)}\n",
    ".viz .badge-clean-bg{fill:var(--s2);fill-opacity:.16;stroke:var(--s2);stroke-width:1.4}\n",
    ".viz .badge-clean-txt{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--s5)}\n",
    ".viz .badge-burn-bg{fill:var(--flag);fill-opacity:.14;stroke:var(--flag);stroke-width:1.4}\n",
    ".viz .badge-burn-txt{font:700 10.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--flag)}\n",
    ".viz .mzi-leg-txt{font:10.5px system-ui,-apple-system,\"Segoe UI\",sans-serif;fill:var(--ink2)}\n",
);

fn metric_tspan(doc: &mut Doc, prefix: &str, series: &str, value: f64, display: &str) {
    doc.text(prefix);
    let src = exact(value);
    doc.open(
        "tspan",
        &[
            ("class", &"ink"),
            ("data-series", &series),
            ("data-index", &0),
            ("data-source", &src),
        ],
    );
    doc.text(display);
    doc.close();
}

fn draw_header(doc: &mut Doc, laid: &OpticalMeshLayout) {
    let s = &laid.summary;
    let x = Px(LEFT_MARGIN);
    let title = format!("Clements MZI photonic mesh: {}", laid.name);
    doc.text_el(
        "text",
        &[("class", &"title"), ("x", &x), ("y", &"28")],
        &title,
    );
    doc.nl();

    doc.open("text", &[("x", &x), ("y", &"48")]);
    metric_tspan(
        doc,
        "waveguides ",
        "waveguide_count",
        s.waveguide_count as f64,
        &s.waveguide_count.to_string(),
    );
    metric_tspan(
        doc,
        " (data ",
        "data_waveguides",
        s.data_waveguides as f64,
        &s.data_waveguides.to_string(),
    );
    metric_tspan(
        doc,
        ", ancilla ",
        "ancilla_waveguides",
        s.ancilla_waveguides as f64,
        &s.ancilla_waveguides.to_string(),
    );
    metric_tspan(
        doc,
        ") · MZIs ",
        "mzi_count",
        s.mzi_count as f64,
        &s.mzi_count.to_string(),
    );
    metric_tspan(
        doc,
        " · phase shifters ",
        "phase_shifter_count",
        s.phase_shifter_count as f64,
        &s.phase_shifter_count.to_string(),
    );
    doc.close();
    doc.nl();

    doc.open("text", &[("x", &x), ("y", &"66")]);
    metric_tspan(
        doc,
        "optical depth ",
        "optical_depth",
        s.optical_depth as f64,
        &s.optical_depth.to_string(),
    );
    metric_tspan(
        doc,
        " cols · swap crossings ",
        "crossing_count",
        s.crossing_count as f64,
        &s.crossing_count.to_string(),
    );
    let loss_str = format!("{:.3} dB", s.insertion_loss_db);
    metric_tspan(
        doc,
        " · insertion loss ",
        "insertion_loss_db",
        s.insertion_loss_db,
        &loss_str,
    );
    let prop_str = format!("{:.3} dB", s.waveguide_propagation_db);
    metric_tspan(
        doc,
        " (prop ",
        "waveguide_propagation_db",
        s.waveguide_propagation_db,
        &prop_str,
    );
    doc.text(")");
    doc.close();
    doc.nl();

    let b = &laid.badge;
    let (bg_cls, txt_cls, state) = if b.zero_garbage {
        ("badge-clean-bg", "badge-clean-txt", "zero")
    } else {
        ("badge-burn-bg", "badge-burn-txt", "nonzero")
    };
    doc.open("g", &[("class", &"mzi-badge"), ("data-garbage", &state)]);
    doc.leaf(
        "rect",
        &[
            ("class", &bg_cls),
            ("x", &Px(b.x)),
            ("y", &Px(b.y)),
            ("width", &Px(b.width)),
            ("height", &Px(b.height)),
            ("rx", &"12"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &txt_cls),
            ("x", &Px(b.x + b.width * 0.5)),
            ("y", &Px(b.y + 15.5)),
            ("text-anchor", &"middle"),
        ],
        &b.text,
    );
    doc.close();
    doc.nl();
}

fn draw_legend(doc: &mut Doc) {
    let y = 88.0;
    let mut x = LEFT_MARGIN;
    doc.open("g", &[("class", &"legend")]);
    doc.leaf(
        "line",
        &[
            ("class", &"wg-data"),
            ("x1", &Px(x)),
            ("y1", &Px(y)),
            ("x2", &Px(x + 22.0)),
            ("y2", &Px(y)),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-leg-txt"),
            ("x", &Px(x + 28.0)),
            ("y", &Px(y + 4.0)),
        ],
        "Data waveguide",
    );
    x += 136.0;
    doc.leaf(
        "line",
        &[
            ("class", &"wg-ancilla"),
            ("x1", &Px(x)),
            ("y1", &Px(y)),
            ("x2", &Px(x + 22.0)),
            ("y2", &Px(y)),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-leg-txt"),
            ("x", &Px(x + 28.0)),
            ("y", &Px(y + 4.0)),
        ],
        "Ancilla waveguide",
    );
    x += 148.0;
    doc.leaf(
        "rect",
        &[
            ("class", &"mzi-box mzi-cnot"),
            ("x", &Px(x)),
            ("y", &Px(y - 7.0)),
            ("width", &"18"),
            ("height", &"14"),
            ("rx", &"3"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-leg-txt"),
            ("x", &Px(x + 24.0)),
            ("y", &Px(y + 4.0)),
        ],
        "2x2 MZI (θ, φ)",
    );
    x += 126.0;
    doc.leaf(
        "circle",
        &[
            ("class", &"mzi-ctrl-dot"),
            ("cx", &Px(x + 6.0)),
            ("cy", &Px(y)),
            ("r", &"4"),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-leg-txt"),
            ("x", &Px(x + 16.0)),
            ("y", &Px(y + 4.0)),
        ],
        "E-O control",
    );
    x += 104.0;
    doc.leaf(
        "line",
        &[
            ("class", &"mzi-cross-x"),
            ("x1", &Px(x)),
            ("y1", &Px(y - 5.0)),
            ("x2", &Px(x + 10.0)),
            ("y2", &Px(y + 5.0)),
        ],
    );
    doc.leaf(
        "line",
        &[
            ("class", &"mzi-cross-x"),
            ("x1", &Px(x + 10.0)),
            ("y1", &Px(y - 5.0)),
            ("x2", &Px(x)),
            ("y2", &Px(y + 5.0)),
        ],
    );
    doc.text_el(
        "text",
        &[
            ("class", &"mzi-leg-txt"),
            ("x", &Px(x + 16.0)),
            ("y", &Px(y + 4.0)),
        ],
        "Swap crossing",
    );
    doc.close();
    doc.nl();
}

fn draw_columns(doc: &mut Doc, columns: &[ColumnGeom], top_y: f64, bot_y: f64) {
    doc.open("g", &[("class", &"mzi-columns")]);
    let band_h = (bot_y - top_y).max(24.0);
    for col in columns {
        doc.open(
            "g",
            &[
                ("class", &"mzi-col"),
                ("data-column", &col.index),
                ("data-crossings", &col.crossings),
            ],
        );
        doc.leaf(
            "rect",
            &[
                ("class", &"mzi-col-band"),
                ("x", &Px(col.x)),
                ("y", &Px(top_y)),
                ("width", &Px(col.width)),
                ("height", &Px(band_h)),
                ("rx", &"5"),
            ],
        );
        let lbl = format!("C{}", col.index);
        doc.text_el(
            "text",
            &[
                ("class", &"mzi-col-lbl"),
                ("x", &Px(col.cx)),
                ("y", &Px(top_y - 6.0)),
                ("text-anchor", &"middle"),
            ],
            &lbl,
        );
        if col.crossings > 0 {
            let clbl = format!("×{}", col.crossings);
            doc.text_el(
                "text",
                &[
                    ("class", &"mzi-col-cross"),
                    ("x", &Px(col.cx)),
                    ("y", &Px(bot_y + 14.0)),
                    ("text-anchor", &"middle"),
                ],
                &clbl,
            );
        }
        doc.close();
    }
    doc.close();
    doc.nl();
}

fn draw_waveguides(doc: &mut Doc, laid: &OpticalMeshLayout) {
    doc.open("g", &[("class", &"mzi-waveguides")]);
    for pair in laid.waveguides.as_chunks::<2>().0 {
        if pair[0].role == WaveguideRole::Ancilla {
            doc.leaf(
                "rect",
                &[
                    ("class", &"wg-anc-band"),
                    ("x", &Px(pair[0].x1)),
                    ("y", &Px(pair[0].y - 8.0)),
                    ("width", &Px(pair[0].x2 - pair[0].x1)),
                    ("height", &Px(RAIL_PAIR_GAP + 16.0)),
                    ("rx", &"4"),
                ],
            );
        }
    }
    for wg in &laid.waveguides {
        let (line_cls, lbl_cls) = match wg.role {
            WaveguideRole::Data => ("wg-data", "wg-lbl"),
            WaveguideRole::Ancilla => ("wg-ancilla", "wg-lbl-anc"),
        };
        let role = wg.role.as_str();
        doc.leaf(
            "line",
            &[
                ("class", &line_cls),
                ("x1", &Px(wg.x1)),
                ("y1", &Px(wg.y)),
                ("x2", &Px(wg.x2)),
                ("y2", &Px(wg.y)),
                ("data-rail", &wg.rail),
                ("data-bit", &wg.bit),
                ("data-role", &role),
                ("data-label", &wg.label),
            ],
        );
        doc.text_el(
            "text",
            &[
                ("class", &lbl_cls),
                ("x", &Px(wg.x1 - 8.0)),
                ("y", &Px(wg.y + 3.5)),
                ("text-anchor", &"end"),
            ],
            &wg.label,
        );
    }
    doc.close();
    doc.nl();
}

#[doc = "Render a resolved Clements MZI layout to a standalone deterministic well-formed XML SVG."]
pub fn render_svg_from_layout(laid: &OpticalMeshLayout) -> String {
    let mut doc = Doc::new();
    let w = Px(laid.canvas_width);
    let h = Px(laid.canvas_height);
    let vb = format_args!("0 0 {w} {h}");
    let s = &laid.summary;
    let loss_exact = exact(s.insertion_loss_db);
    let zero_s = if laid.badge.zero_garbage {
        "true"
    } else {
        "false"
    };
    doc.open(
        "svg",
        &[
            ("xmlns", &"http://www.w3.org/2000/svg"),
            ("class", &"viz optical-mzi"),
            ("viewBox", &vb),
            ("width", &w),
            ("height", &h),
            ("role", &"img"),
            ("data-view", &"optical-mzi"),
            ("data-mesh", &laid.name),
            ("data-waveguides", &s.waveguide_count),
            ("data-data-waveguides", &s.data_waveguides),
            ("data-ancilla-waveguides", &s.ancilla_waveguides),
            ("data-mzis", &s.mzi_count),
            ("data-optical-depth", &s.optical_depth),
            ("data-crossings", &s.crossing_count),
            ("data-insertion-loss-db", &loss_exact),
            ("data-zero-garbage", &zero_s),
        ],
    );
    let title = format!("Clements MZI photonic mesh: {}", laid.name);
    doc.text_el("title", &[], &title);
    doc.text_el(
        "desc",
        &[],
        "Dual-rail silicon-photonics Clements rectangular Mach-Zehnder Interferometer mesh diagram with waveguide roles, 2x2 phase-shifter angles, swap crossings, optical depth, insertion loss, and zero-garbage verification badge.",
    );
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(OPTICAL_SVG_CSS);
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

    draw_header(&mut doc, laid);
    draw_legend(&mut doc);

    let top_y = TOP_HEADER - 14.0;
    let bot_y = laid
        .waveguides
        .last()
        .map_or(TOP_HEADER + 32.0, |wg| wg.y + 14.0);
    draw_columns(&mut doc, &laid.columns, top_y, bot_y);
    draw_waveguides(&mut doc, laid);
    draw_crossings(&mut doc, &laid.crossings);

    doc.open("g", &[("class", &"mzi-cells")]);
    for m in &laid.mzis {
        draw_mzi(&mut doc, m);
    }
    doc.close();
    doc.nl();

    draw_absorbers(&mut doc, &laid.absorbers);
    doc.finish()
}

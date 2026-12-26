//! Layer palette CSS, layer ordering, and legend rendering for `macro_svg`.

use std::fmt::Write;

use super::{MARGIN_X, fmt_px, xml_escape};
use crate::rules::{Layer, Rules};

pub(super) const CSS: &str = concat!(
    ".macro{color-scheme:light dark;--bg:#ffffff;--panel:#f7f8fa;--ink:#161b22;--ink2:#57606a;",
    "--grid:#d8dee4;--pass:#1a7f37;--fail:#cf222e;--tap:#8250df;--fill:#6e7781;}\n",
    ".macro text{font:11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink2)}\n",
    ".macro .bg{fill:var(--bg)}\n",
    ".macro .title{font:700 15px system-ui,-apple-system,sans-serif;fill:var(--ink)}\n",
    ".macro .sub{font:11.5px system-ui,-apple-system,sans-serif;fill:var(--ink2)}\n",
    ".macro .panel{fill:var(--panel);stroke:var(--grid);stroke-width:1}\n",
    ".macro .cell-box{fill:none;stroke:#1f2328;stroke-width:1.2;stroke-dasharray:4 2}\n",
    ".macro .region-tap{fill:#8250df;fill-opacity:.07;stroke:#8250df;stroke-width:1;stroke-dasharray:3 2}\n",
    ".macro .region-fill{fill:#6e7781;fill-opacity:.06;stroke:#8c959f;stroke-width:.8;stroke-dasharray:2 2}\n",
    ".macro .l-nwell{fill:#9be9a8;fill-opacity:.22}\n",
    ".macro .l-active{fill:#2da44e;fill-opacity:.58}\n",
    ".macro .l-gate{fill:#d1242f;fill-opacity:.50}\n",
    ".macro .l-mol{fill:#bf8700;fill-opacity:.70}\n",
    ".macro .l-m1{fill:#0969da;fill-opacity:.72}\n",
    ".macro .l-pwr{fill:#0550ae;fill-opacity:.85}\n",
    ".macro .l-m2{fill:#fb8f44;fill-opacity:.80}\n",
    ".macro .l-m3{fill:#8250df;fill-opacity:.78}\n",
    ".macro .l-m4{fill:#008a8a;fill-opacity:.75}\n",
    ".macro .l-m5{fill:#cf222e;fill-opacity:.82}\n",
    ".macro .l-via{fill:#24292f;fill-opacity:.92}\n",
    ".macro .cell-lbl{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".macro .pin-lbl{font:600 8.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--ink)}\n",
    ".macro .clk-lbl{font:700 9.5px ui-monospace,SFMono-Regular,Menlo,monospace;fill:#cf222e}\n",
    ".macro .badge-ok{fill:#dafbe1;stroke:var(--pass);stroke-width:1.4}\n",
    ".macro .badge-ok-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--pass)}\n",
    ".macro .badge-err{fill:#ffebe9;stroke:var(--fail);stroke-width:1.4}\n",
    ".macro .badge-err-txt{font:700 11px ui-monospace,SFMono-Regular,Menlo,monospace;fill:var(--fail)}\n",
    ".macro .drc-ring{fill:#cf222e;fill-opacity:.18;stroke:#cf222e;stroke-width:1.8}\n",
    ".macro .drc-x{stroke:#cf222e;stroke-width:1.8;fill:none}\n",
);

pub(super) fn layer_order(r: &Rules) -> [(Layer, &'static str, &'static str); 12] {
    let l = &r.layers;
    [
        (l.nwell, "nwell", "l-nwell"),
        (l.active, "active", "l-active"),
        (l.gate, "gate", "l-gate"),
        (l.lisd, "lisd", "l-mol"),
        (l.lig, "lig", "l-mol"),
        (l.m1, "m1", "l-m1"),
        (l.v0, "v0", "l-via"),
        (l.m2, "m2", "l-m2"),
        (l.v1, "v1", "l-via"),
        (l.m3, "m3", "l-m3"),
        (l.m4, "m4", "l-m4"),
        (l.m5, "m5", "l-m5"),
    ]
}

pub(super) fn draw_legend(out: &mut String, y: f64) -> Result<(), String> {
    let items = [
        ("l-nwell", "NWELL"),
        ("l-active", "ACTIVE"),
        ("l-gate", "GATE"),
        ("l-mol", "MOL"),
        ("l-pwr", "VDD/VSS"),
        ("l-m1", "M1"),
        ("l-m2", "M2"),
        ("l-m3", "M3"),
        ("l-m4", "M4 CLK"),
        ("l-m5", "M5 SPINE"),
        ("l-via", "VIA"),
    ];
    out.push_str("<g class=\"legend\">\n");
    let mut x = MARGIN_X;
    for (cls, label) in items {
        let _ = writeln!(
            out,
            "<rect class=\"{cls}\" x=\"{}\" y=\"{}\" width=\"12\" height=\"10\" rx=\"2\"/>",
            fmt_px(x)?,
            fmt_px(y - 8.0)?
        );
        let _ = writeln!(
            out,
            "<text x=\"{}\" y=\"{}\">{}</text>",
            fmt_px(x + 16.0)?,
            fmt_px(y + 1.0)?,
            xml_escape(label)
        );
        x += 16.0 + label.len() as f64 * 6.8 + 14.0;
    }
    out.push_str("</g>\n");
    Ok(())
}

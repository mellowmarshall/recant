//! The colours and the style sheet every SVG and the page carry: chart
//! inks, eight categorical series slots (one per clock phase) in a fixed
//! order (a line `l`, a filled marker `m` and a hollow marker `o` per
//! slot), and a one-hue sequential ramp for the tank-load heat map, each
//! with its own dark-mode step. No external fonts or sheets.

use std::fmt::Write;

/// Categorical slots, light surface (fixed order; never cycled).
pub const SERIES_LIGHT: [&str; 8] = [
    "#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647",
];

/// Categorical slots, dark surface (the same hues, stepped).
pub const SERIES_DARK: [&str; 8] = [
    "#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263",
];

/// Heat-map classes, light surface: class 0 (no stages) neutral, then
/// blue from light to dark.
pub const RAMP_LIGHT: [&str; 7] = [
    "#efefef", "#b6d5f8", "#84b9f3", "#519ced", "#257de0", "#1b64be", "#0f4a96",
];

/// Heat-map classes, dark surface: class 0 neutral, then blue from dark
/// to light.
pub const RAMP_DARK: [&str; 7] = [
    "#2a2a2a", "#0f4a96", "#1b64be", "#257de0", "#519ced", "#84b9f3", "#b6d5f8",
];

/// The charge-map fills `k0..k3` (word 0, live, parked at peak, parked
/// NullZero): the neutral class, then series slots 0, 1 and 6, so the
/// four states differ in hue and in lightness in both schemes.
pub const CHARGE_FILLS: [&str; 4] = ["--q0", "--s0", "--s1", "--s6"];

/// The number of heat-map classes above class 0.
pub const RAMP_STEPS: usize = RAMP_LIGHT.len() - 1;

/// The heat-map class of `v` on a scale whose top is `max`: 0 for no
/// stages, else 1..=[`RAMP_STEPS`] by equal shares of `max`.
pub fn ramp_class(v: f64, max: f64) -> usize {
    match v > 0.0 && max > 0.0 {
        true => ((v / max * RAMP_STEPS as f64).ceil() as usize).clamp(1, RAMP_STEPS),
        false => 0,
    }
}

fn vars(out: &mut String, ink: [&str; 6], series: &[&str; 8], ramp: &[&str; 7]) {
    let names = ["surface", "ink", "ink2", "grid", "axis", "flag"];
    for (n, v) in names.iter().zip(ink) {
        let _ = write!(out, "--{n}:{v};");
    }
    for (i, v) in series.iter().enumerate() {
        let _ = write!(out, "--s{i}:{v};");
    }
    for (i, v) in ramp.iter().enumerate() {
        let _ = write!(out, "--q{i}:{v};");
    }
}

/// The style sheet (CSS, no `<` or `&`): custom properties on `.viz` for
/// both colour schemes, then the classes the views use.
pub fn style() -> String {
    let mut s = String::from(".viz{color-scheme:light dark;");
    let light = [
        "#ffffff", "#191919", "#666666", "#e7e7e7", "#c2c2c2", "#dc3c3d",
    ];
    let dark = [
        "#191919", "#efefef", "#9c9c9c", "#303030", "#474747", "#eb6263",
    ];
    vars(&mut s, light, &SERIES_LIGHT, &RAMP_LIGHT);
    s.push_str("}\n@media (prefers-color-scheme: dark){.viz{");
    vars(&mut s, dark, &SERIES_DARK, &RAMP_DARK);
    s.push_str("}}\n");
    s.push_str(concat!(
        ".viz text{font:12px system-ui,-apple-system,\"Segoe UI\",sans-serif;fill:var(--ink2)}\n",
        ".viz .bg{fill:var(--surface)}\n",
        ".viz .title{font-size:15px;font-weight:600;fill:var(--ink)}\n",
        ".viz .ink{fill:var(--ink)}\n",
        ".viz .grid{stroke:var(--grid);stroke-width:1}\n",
        ".viz .axis{stroke:var(--axis);stroke-width:1}\n",
        ".viz .flag{fill:none;stroke:var(--flag);stroke-width:2}\n",
        ".viz text.flag{fill:var(--flag);stroke:none;font-weight:700;font-size:16px;letter-spacing:.08em}\n",
        ".viz .range{stroke-width:3;stroke-linecap:round}\n",
        ".viz .dash{stroke-dasharray:6 4}\n",
    ));
    for i in 0..SERIES_LIGHT.len() {
        let _ = writeln!(
            s,
            ".viz .l{i}{{stroke:var(--s{i});fill:none;stroke-width:2}}\n.viz .m{i}{{fill:var(--s{i});stroke:var(--surface);stroke-width:1}}\n.viz .o{i}{{fill:var(--surface);stroke:var(--s{i});stroke-width:1.5}}"
        );
    }
    for i in 0..RAMP_LIGHT.len() {
        let _ = writeln!(s, ".viz .q{i}{{fill:var(--q{i})}}");
    }
    for (i, v) in CHARGE_FILLS.iter().enumerate() {
        let _ = writeln!(s, ".viz .k{i}{{fill:var({v})}}");
    }
    s
}

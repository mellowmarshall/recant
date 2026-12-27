//! Standalone, bottom-up SVG rendering of stack profiles.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;

use crate::profile::pct_of;
use crate::profile_arch::ArchKind;
use crate::profile_stack::{StackCounts, StackPath, StackProfile, add_bucket};

const WIDTH: usize = 1200;
const MARGIN: usize = 16;
const HEADER: usize = 62;
const PITCH: usize = 24;
const MIN_TEXT_PX: f64 = 36.0;

fn xml(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\u{fffe}' | '\u{ffff}' => out.push('�'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
}

fn color(name: &str, arch: ArchKind) -> &'static str {
    let palette = match arch {
        ArchKind::PisaT => ["#fb9064", "#ffc266", "#ef806e", "#f8aa54", "#ffd58b"],
        ArchKind::Adiabatic2Lal => ["#5dd4b1", "#60cbd4", "#8ee6bd", "#49c2ad", "#95dac9"],
        ArchKind::Rtwo8Phase => ["#a6b8ff", "#bcadf3", "#74cdfa", "#7eb1ed", "#99d7f0"],
        ArchKind::OpticalMzi => ["#ed91bd", "#f9af9c", "#daabf9", "#ffb9d0", "#e194df"],
    };
    let hash = name
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    palette[hash as usize % palette.len()]
}

fn label(out: &mut String, name: &str, x: f64, y: usize, width: f64) {
    if width < MIN_TEXT_PX {
        return;
    }
    let fit = ((width - 10.0) / 8.0) as usize;
    let mut text: String = name.chars().take(fit + 1).collect();
    if text.chars().count() > fit {
        text.pop();
        text.pop();
        text.push('…');
    }
    let _ = write!(
        out,
        r#"<text x="{:.3}" y="{}" textLength="{}" lengthAdjust="spacingAndGlyphs">"#,
        x + 5.0,
        y + 16,
        text.chars().count() * 8
    );
    xml(out, &text);
    out.push_str("</text>");
}

type Rows = BTreeMap<StackPath, StackCounts>;

/// Redistribute the global overflow bucket under the correct parents
/// for display. Each parent's unrepresented children are exactly the
/// difference between inclusive, self and visible child histograms.
fn display_rows(profile: &StackProfile) -> Cow<'_, Rows> {
    if profile.truncated_paths == 0 {
        return Cow::Borrowed(&profile.paths);
    }
    let mut rows = profile.paths.clone();
    rows.retain(|_, row| !row.truncated);
    let mut missing = BTreeMap::<&[Arc<str>], [u64; 10]>::new();
    for (path, row) in &rows {
        if let Some(parent) = missing.get_mut(&path[..path.len() - 1]) {
            for (count, child) in parent.iter_mut().zip(row.inclusive_opcodes) {
                *count -= child;
            }
        }
        missing.insert(
            path,
            std::array::from_fn(|i| row.inclusive_opcodes[i] - row.self_opcodes[i]),
        );
    }
    let mut extra = Vec::new();
    for (path, hist) in missing {
        let steps = hist.iter().sum();
        if steps > 0 {
            extra.push((
                path.to_vec(),
                StackCounts {
                    self_steps: steps,
                    inclusive_steps: steps,
                    self_opcodes: hist,
                    inclusive_opcodes: hist,
                    ..Default::default()
                },
            ));
        }
    }
    for (parent, counts) in extra {
        add_bucket(&mut rows, parent, counts);
    }
    Cow::Owned(rows)
}

impl StackProfile {
    /// A standalone SVG with widths proportional to inclusive cost. Use
    /// [`ArchKind::PisaT`] for instruction widths. Each tooltip includes
    /// all models, even when a label is too narrow to fit.
    pub fn to_flamegraph_svg(&self, arch: ArchKind) -> String {
        let rows = display_rows(self);
        let total = arch.cost(&self.root().inclusive_opcodes);
        render_svg(
            &rows,
            arch.name(),
            "callers below callees",
            self.total_steps,
            total,
            |row| (arch.cost(&row.inclusive_opcodes), arch),
            |out, row, cost| {
                let _ = write!(
                    out,
                    " | inclusive_steps={} | self_steps={} | {:.2}% of total steps | {:.2}% of total cost",
                    row.inclusive_steps,
                    row.self_steps,
                    pct_of(row.inclusive_steps, self.total_steps),
                    100.0 * cost as f64 / total as f64
                );
                for model in ArchKind::ALL {
                    let _ = write!(
                        out,
                        " | {}={}",
                        model.name(),
                        model.cost(&row.inclusive_opcodes)
                    );
                }
            },
        )
    }
}

/// Lay out a sorted, prefix-closed forest. All data-dependent labels pass
/// through the same XML encoder. Detail writers supply numeric fields.
pub(crate) fn render_svg<T>(
    rows: &BTreeMap<StackPath, T>,
    title: &'static str,
    hierarchy: &'static str,
    steps: u64,
    total: u128,
    style: impl Fn(&T) -> (u128, ArchKind),
    detail: impl Fn(&mut String, &T, u128),
) -> String {
    let levels = rows.keys().map(Vec::len).max().unwrap_or(1);
    let height = HEADER + levels * PITCH + MARGIN;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" height="{height}">
<g font-family="monospace" font-size="13" fill="#182334">
<text x="{MARGIN}" y="23" font-size="17" font-weight="bold">{} &#183; {} steps &#183; {total} cost units</text>
<text x="{MARGIN}" y="44">[I] UNCALIBRATED &#183; width by inclusive cost &#183; {hierarchy}</text>
"##,
        title, steps
    );
    if total == 0 {
        let message = if steps == 0 {
            "No completed steps"
        } else {
            "No active cost"
        };
        let _ = writeln!(out, r#"<text x="{MARGIN}" y="78">{message}</text>"#);
    } else {
        let scale = (WIDTH - 2 * MARGIN) as f64 / total as f64;
        let mut next = vec![0u128; levels + 1];
        for (path, row) in rows.iter() {
            let depth = path.len() - 1;
            let (cost, arch) = style(row);
            let start = next[depth];
            next[depth] += cost;
            next[depth + 1] = start;
            let x = MARGIN as f64 + start as f64 * scale;
            let y = HEADER + (levels - path.len()) * PITCH;
            let width = cost as f64 * scale;
            let name = path.last().unwrap();
            let fill = color(name, arch);
            out.push_str("<g><title>stack_path=");
            xml(&mut out, &path.join(";"));
            detail(&mut out, row, cost);
            let _ = write!(
                out,
                r##"</title><rect x="{x:.3}" y="{y}" width="{width:.6}" height="23" fill="{fill}" stroke="#fff" stroke-width="0.5"/>"##
            );
            label(&mut out, name, x, y, width);
            out.push_str("</g>\n");
        }
    }
    out.push_str("</g>\n</svg>\n");
    out
}

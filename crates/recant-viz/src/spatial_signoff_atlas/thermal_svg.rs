use super::{Atlas, SignoffAtlasError as Error, svg::Panel};
use std::collections::BTreeSet;

const HEADERS: &[(f64, &str)] = &[
    (28.0, "Fabric"),
    (138.0, "FIFO"),
    (194.0, "Send"),
    (257.0, "Recv"),
    (323.0, "EDP / full"),
    (524.0, "Peak °C"),
    (618.0, "Active"),
    (700.0, "Stalled"),
    (784.0, "Duty"),
    (886.0, "Signoff"),
];

pub(super) fn render(atlas: &Atlas) -> Result<String, Error> {
    let rows = &atlas.data.thermal;
    let groups = rows.iter().map(|r| &r.workload).collect::<BTreeSet<_>>();
    let height = 66.0 + groups.len() as f64 * 62.0 + rows.len() as f64 * 24.0;
    let mut p = Panel::new(
        "thermal",
        height,
        "Timed GALS · FIFO backpressure",
        "Send / recv stalls · Red marks full EDP · Active (blue), stalled (orange), idle (gray)",
    )?;
    let max = atlas.ratios.iter().copied().fold(1.0, f64::max);
    let mut y = 52.0;
    let mut previous = None;
    for (i, (r, &ratio)) in rows.iter().zip(&atlas.ratios).enumerate() {
        if previous != Some(&r.workload) {
            y += 30.0;
            p.label(28.0, y, "workload", &r.workload, 100);
            p.headings(y + 22.0, HEADERS);
            previous = Some(&r.workload);
            y += 32.0;
        }
        y += 24.0;
        if r.fabric != rows[i.saturating_sub(1)].fabric {
            p.divider(y - 16.0);
        }
        p.row("thermal", i, &r.workload);
        let info = format!("{} bit/s · {} J s", r.bit_rate_bps, r.edp_j_s);
        p.doc.text_el("desc", &[], &info);
        p.label(28.0, y, "fabric", r.fabric.key(), 14);
        p.label(138.0, y, "depth", r.depth.key(), 6);
        for (x, key, count) in [
            (194.0, "send_stalls", r.send_stalls),
            (257.0, "recv_stalls", r.recv_stalls),
        ] {
            p.label(x, y, key, &count.to_string(), 7);
        }
        p.metric(323.0, y, "edp_full_ratio", ratio);
        p.bar(418.0, y, 86.0, "track", "edp_scale")?;
        p.bar(418.0, y, 86.0 * (ratio / max), "m6", "edp_full_ratio")?;
        p.marker(418.0 + 86.0 / max, y, "full", 1.0)?;
        p.metric(524.0, y, "peak_c", r.peak_c);
        p.metric(618.0, y, "active", r.active);
        p.metric(700.0, y, "stalled", r.stalled);
        p.bar(784.0, y, 84.0, "track", "makespan")?;
        let active = 84.0 * r.active;
        p.bar(784.0, y, active, "m0", "active")?;
        p.bar(784.0 + active, y, 84.0 * r.stalled, "m1", "stalled")?;
        p.label(886.0, y, "verdict", &format!("{:?}", r.verdict), 15);
        p.doc.close();
    }
    Ok(p.doc.finish())
}

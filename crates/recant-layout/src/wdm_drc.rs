//! Independent geometric signoff. Reconstruct segments and crossing locations
//! from final polylines without consulting search tracks, occupancy or costs.

use std::collections::BTreeSet;

use crate::island_floorplan::{Floorplan, MAX_UM, Point};
use crate::shapes::Rect;
use crate::wdm_router::{OpticalMetrics, Pad, RoutedLink, WdmRouting, resolve};

/// Recheck dimensions, guards, pad declarations and minimum channel width.
pub fn check_placement(die: &Floorplan) -> Result<(), String> {
    die.rules.validate()?;
    if !(1..=16).contains(&die.islands.len())
        || !(1..=MAX_UM).contains(&die.width_um)
        || !(1..=MAX_UM).contains(&die.height_um)
    {
        return Err("invalid die bounds or island count".into());
    }
    let mut names = BTreeSet::new();
    for (i, island) in die.islands.iter().enumerate() {
        let s = &island.spec;
        s.validate(&die.rules)?;
        let a = island.core;
        if !names.insert(&s.name)
            || !die.contains((a.x0, a.y0))
            || !die.contains((a.x1, a.y1))
            || a.w() != s.width_um
            || a.h() != s.height_um
        {
            return Err(format!("invalid footprint or duplicate name on {}", s.name));
        }
        let guard = island.keepout();
        if !die.contains((guard.x0, guard.y0)) || !die.contains((guard.x1, guard.y1)) {
            return Err(format!("guard outside die on {}", s.name));
        }
        for other in &die.islands[..i] {
            let b = other.core;
            let gap = (b.x0 - a.x1)
                .max(a.x0 - b.x1)
                .max(b.y0 - a.y1)
                .max(a.y0 - b.y1);
            if guard.touches(&other.keepout()) || gap < die.rules.channel_spacing_um {
                return Err(format!(
                    "island overlap or channel violation: {}, {}",
                    s.name, other.spec.name
                ));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Segment {
    link: usize,
    index: usize,
    bounds: Rect,
}

fn trace(
    die: &Floorplan,
    segments: &mut Vec<Segment>,
    id: usize,
    guide: &RoutedLink,
    [tx, rx]: [Pad; 2],
) -> Result<i64, String> {
    let path = &guide.points;
    if path.len() < 2
        || path[0] != tx.point
        || path[path.len() - 1] != rx.point
        || !tx.edge.outward(tx.point, path[1])
        || !rx.edge.outward(rx.point, path[path.len() - 2])
    {
        return Err("wrong endpoint or coupler direction".into());
    }
    if path.iter().any(|&p| !die.contains(p)) {
        return Err("waveguide outside die".into());
    }
    let mut length = 0_i64;
    let mut previous = None;
    for (index, pair) in path.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        let bounds = Rect::new(a.0, a.1, b.0, b.1);
        let horizontal = bounds.h() == 0;
        if horizontal == (bounds.w() == 0) {
            return Err("zero-length or non-Manhattan segment".into());
        }
        if previous == Some(horizontal) {
            return Err("redundant vertex or collinear reversal".into());
        }
        previous = Some(horizontal);
        let run = bounds.w() + bounds.h();
        if run < 2 * die.rules.min_bend_radius_um {
            return Err("straight run shorter than two bend radii".into());
        }
        for (j, island) in die.islands.iter().enumerate() {
            if !island.keepout().touches(&bounds) {
                continue;
            }
            let stub =
                (j == tx.island && index == 0) || (j == rx.island && index + 2 == path.len());
            if !stub || run <= island.spec.guard_ring_um {
                return Err(format!(
                    "waveguide intrusion into {} or its guard",
                    island.spec.name
                ));
            }
        }
        length = length.checked_add(run).ok_or("waveguide length overflow")?;
        segments.push(Segment {
            link: id,
            index,
            bounds,
        });
    }
    Ok(length)
}

fn parallel(a: Rect, b: Rect, spacing: i64) -> Result<(), String> {
    if a.touches(&b) {
        return Err("collinear overlap or contact".into());
    }
    let gap = |lo: i64, hi: i64, start: i64, end: i64| {
        if start > hi {
            start - hi
        } else if lo > end {
            lo - end
        } else {
            0
        }
    };
    let dx = gap(a.x0, a.x1, b.x0, b.x1);
    let dy = gap(a.y0, a.y1, b.y0, b.y1);
    if dx.pow(2) + dy.pow(2) < spacing.pow(2) {
        return Err("parallel waveguide spacing".into());
    }
    Ok(())
}

fn intersection(a: Segment, b: Segment, spacing: i64) -> Result<Option<Point>, String> {
    if a.link == b.link && a.index.abs_diff(b.index) == 1 {
        return Ok(None);
    }
    let (u, v) = (a.bounds, b.bounds);
    if (u.h() == 0) == (v.h() == 0) {
        parallel(u, v, spacing)?;
        return Ok(None);
    }
    let (h, v) = if u.h() == 0 { (u, v) } else { (v, u) };
    let (x, y) = (v.x0, h.y0);
    if !(h.x0..=h.x1).contains(&x) || !(v.y0..=v.y1).contains(&y) {
        return Ok(None);
    }
    if a.link == b.link || x == h.x0 || x == h.x1 || y == v.y0 || y == v.y1 {
        return Err("self-crossing or crossing on bend or pad".into());
    }
    Ok(Some((x, y)))
}

/// Audit all segments including pad stubs, then verify each crossing marker,
/// both per-link counts, and all optical metrics. Returns the first violation.
pub fn check_wdm_drc(die: &Floorplan, bus: &WdmRouting) -> Result<(), String> {
    check_placement(die)?;
    let pads = resolve(die, bus.links.iter().map(|g| &g.link))?;
    let mut segments = Vec::new();
    let mut lengths = Vec::new();
    let mut bends = Vec::new();
    for (id, (guide, ends)) in bus.links.iter().zip(pads).enumerate() {
        let length = trace(die, &mut segments, id, guide, ends)
            .map_err(|e| format!("{}: {e}", guide.link.name))?;
        lengths.push(length);
        bends.extend_from_slice(&guide.points[1..guide.points.len() - 1]);
    }
    let mut counts = vec![0; bus.links.len()];
    let mut crossings = Vec::new();
    let r = &die.rules;
    for (i, &a) in segments.iter().enumerate() {
        for &b in &segments[..i] {
            if let Some((x, y)) = intersection(a, b, r.min_waveguide_spacing_um)? {
                if bends.iter().chain(&crossings).any(|&(u, v)| {
                    (x - u).pow(2) + (y - v).pow(2) < r.min_crossing_clearance_um.pow(2)
                }) {
                    return Err(format!("crossing clearance at ({x},{y})"));
                }
                crossings.push((x, y));
                counts[a.link] += 1;
                counts[b.link] += 1;
            }
        }
    }
    crossings.sort_unstable();
    if crossings != bus.crossings {
        return Err("geometric crossing locations disagree with routing".into());
    }
    for (i, guide) in bus.links.iter().enumerate() {
        if guide.metrics.crossings != counts[i] {
            return Err(format!("incorrect crossing count on {}", guide.link.name));
        }
        let expected = OpticalMetrics::extract(r, lengths[i], guide.points.len() - 2, counts[i])?;
        if guide.metrics != expected {
            return Err(format!(
                "incorrect optical extraction on {}",
                guide.link.name
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

//! The lanes of an irregular slice (issue #1089, #39 slice 9): a chain of
//! mixed functions a level, levels of different sizes and fanout (the
//! ripple-carry adder), its stages in the bit rows of
//! [`crate::slice_stage::stages`].
//!
//! **Wires.** Each net of a bit row is a wire: the ports of the row's
//! cells on it, each port's drop columns and the tracks its drops reach,
//! its cell alone, on the port's slice net
//! ([`crate::lane_plan::reach_as`]).
//!
//! **Channels.** A signal net in several bit rows gets its M5 trunk first
//! ([`crate::m5_channel`]'s rules: on the M5 pitch, inside the cells'
//! width, two pitches from every other trunk): the x nearest to all its
//! ports, nets taken left to right by their preferred x.
//!
//! **Windows.** Each wire's drops keep to an x window
//! ([`crate::grid::Grid::windows`]): each port's column nearest the
//! wire's centre (its trunk, else the point nearest to all its ports),
//! [`SLACK`] columns either side. A grid net runs from its spine (phases
//! left, clamps right) to its farthest port's farthest column.
//! A wire's planned M4 is its window with its trunk, `v3_reach + m4_run`
//! on each side ([`crate::grid_route::planned`]).
//!
//! **Tracks.** Each grid net has one track in every row it is in, the
//! same in all (its M5 spine crosses them all): [`PLAN`]'s when its ports
//! reach it, else the lowest free one they all reach. In each row, its
//! signal wires share every track: a wire takes a track all its ports
//! reach whose planned M4 keeps `m4_tip_space` from the others on it, and
//! from those on the next tracks that or a parallel run of `m4_run`, and
//! every cell it is in still fits its drops ([`Probe`]); at each step the
//! wire with the fewest such tracks (the fewest reached, then the
//! longest, among equals) on its lowest first, by a bounded backtracking
//! search. The grid nets' tracks are found first, every cell fitting
//! their drops.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::columns::Columns;
use crate::grid::{Grid, Lane, PLAN, Spine, Window, flipped, v3_reach};
use crate::grid_route;
use crate::lane_plan::{Reach, reach_as};
use crate::m5_channel::Trunk;
use crate::rules::Rules;
use crate::slice_stage::Stage;

/// The M3 columns a window reaches past a wire's nearest columns.
pub const SLACK: i64 = 3;

/// The most wires a row's search places before it gives up.
const BUDGET: usize = 1 << 12;

/// An irregular slice's lanes, trunks and drop windows.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Every row's [`PLAN`]`.len()` lanes, row by row.
    pub lanes: Vec<Lane>,
    /// The M5 channels.
    pub trunks: Vec<Trunk>,
    /// Each wire's drop window, by bit row and net.
    pub windows: BTreeMap<(usize, String), Window>,
}

/// One net of one bit row (module notes).
#[derive(Debug, Clone)]
struct Wire {
    row: usize,
    net: String,
    /// Each port's drop columns.
    ports: Vec<Vec<i64>>,
    /// The stages its ports are in.
    cells: BTreeSet<usize>,
    /// The tracks every port reaches.
    tracks: BTreeSet<usize>,
    /// The grid net's spine side.
    grid: Option<Spine>,
    window: Window,
}

/// The spine side of a grid net, by its name.
fn side(net: &str) -> Option<Spine> {
    match () {
        _ if net.starts_with("ph") => Some(Spine::Left),
        _ if net.starts_with("cl") => Some(Spine::Right),
        _ => None,
    }
}

/// The x nearest to all of `ports` (the least total distance to their
/// column ranges; the lowest among equals).
fn centre(ports: &[&Vec<i64>]) -> i64 {
    let ends: Vec<(i64, i64)> = (ports.iter())
        .filter_map(|p| Some((*p.first()?, *p.last()?)))
        .collect();
    let cost = |x: i64| -> i64 { ends.iter().map(|(a, b)| (a - x).max(x - b).max(0)).sum() };
    (ends.iter().flat_map(|(a, b)| [*a, *b]))
        .min_by_key(|x| (cost(*x), *x))
        .unwrap_or(0)
}

/// The wires of `stages` (module notes), row by row in stage order.
fn wires(r: &Rules, cols: &Columns, stages: &[Stage]) -> Vec<Wire> {
    let mut reached: BTreeMap<(usize, bool), Reach> = BTreeMap::new();
    let mut out: Vec<Wire> = Vec::new();
    let mut by_row: BTreeMap<usize, HashMap<String, usize>> = BTreeMap::new();
    for (k, st) in stages.iter().enumerate() {
        let op = (cols.cells.iter())
            .position(|(o, _)| *o == st.op)
            .unwrap_or(0);
        let (ports, tracks, columns) = reached
            .entry((op, flipped(st.level)))
            .or_insert_with(|| reach_as(r, cols, st, &|p| st.net(p)));
        let dx = cols.origin(st).0;
        for ((p, t), xs) in ports.iter().zip(tracks.iter()).zip(columns.iter()) {
            let (net, xs) = (st.net(p), xs.iter().map(|x| x + dx).collect());
            if let Some(&idx) = by_row.get(&st.bit).and_then(|m| m.get(net.as_str())) {
                let w = &mut out[idx];
                w.ports.push(xs);
                w.cells.insert(k);
                w.tracks.retain(|x| t.contains(x));
            } else {
                by_row
                    .entry(st.bit)
                    .or_default()
                    .insert(net.clone(), out.len());
                out.push(Wire {
                    row: st.bit,
                    grid: side(&net),
                    net,
                    ports: vec![xs],
                    cells: BTreeSet::from([k]),
                    tracks: t.iter().copied().collect(),
                    window: Window {
                        drops: (0, 0),
                        m4: (0, 0),
                    },
                });
            }
        }
    }
    out
}

/// The trunks of the signal nets of `wires` in several bit rows, in a
/// slice `width` wide (module notes).
fn trunks(r: &Rules, wires: &[Wire], width: i64, share: bool) -> Result<Vec<Trunk>, String> {
    let p = r.m5_pitch;
    let mut rows: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for w in wires.iter().filter(|w| w.grid.is_none()) {
        rows.entry(&w.net).or_default().insert(w.row);
    }
    let mut wanted = Vec::new();
    for (net, rs) in rows.iter().filter(|(_, rs)| rs.len() > 1) {
        let ports: Vec<&Vec<i64>> = (wires.iter())
            .filter(|w| w.net == *net)
            .flat_map(|w| &w.ports)
            .collect();
        let x0 = (centre(&ports) + p / 2).div_euclid(p) * p;
        let span = (*rs.first().unwrap(), *rs.last().unwrap());
        wanted.push((net, x0, span));
    }
    wanted.sort_by_key(|&(net, x, _)| (x, net));
    let mut out: Vec<(Trunk, (usize, usize))> = Vec::new();
    for (net, x0, span) in wanted {
        let free = |x: i64| {
            (2 * p..=width - 2 * p).contains(&x)
                && out.iter().all(|(t, o)| {
                    (share && (span.1 + 1 < o.0 || o.1 + 1 < span.0)) || (t.x - x).abs() >= 2 * p
                })
        };
        let x = (0..=width / p)
            .flat_map(|k| [x0 + k * p, x0 - k * p])
            .find(|x| free(*x))
            .ok_or(format!("{net}: no free M5 track in {} nm", r.dbu.nm(width)))?;
        out.push((
            Trunk {
                net: net.to_string(),
                x,
            },
            span,
        ));
    }
    Ok(out.into_iter().map(|(t, _)| t).collect())
}

/// The M4 of a wire of drop window `(lo, hi)` and trunk `trunk`: both,
/// `v3_reach` past the drops and the V4's M4 end past the trunk, at least
/// `m4_run` long.
fn planned(r: &Rules, (lo, hi): (i64, i64), trunk: Option<i64>) -> (i64, i64) {
    let (reach, v4) = (v3_reach(r), r.v4_w / 2 + r.v4_m4_end);
    let (lo, hi) = (lo.saturating_sub(reach), hi.saturating_add(reach));
    let (lo, hi) = trunk.map_or((lo, hi), |x| (lo.min(x - v4), hi.max(x + v4)));
    let pad = (r.m4_run - hi.saturating_sub(lo)).max(0);
    (lo - pad / 2, hi + pad - pad / 2)
}

/// Set each wire's window (module notes).
fn windows(r: &Rules, wires: &mut [Wire], trunks: &[Trunk]) {
    let s = SLACK * r.m3_track_pitch;
    let far = i64::MAX / 4;
    for w in wires.iter_mut() {
        let trunk = trunks.iter().find(|t| t.net == w.net).map(|t| t.x);
        let near = |xs: &Vec<i64>, c: i64| xs.iter().copied().min_by_key(|x| ((x - c).abs(), *x));
        let drops = match w.grid {
            Some(Spine::Left) => (
                -far,
                w.ports
                    .iter()
                    .filter_map(|p| p.last())
                    .max()
                    .map_or(0, |x| *x),
            ),
            Some(Spine::Right) => (
                w.ports
                    .iter()
                    .filter_map(|p| p.first())
                    .min()
                    .map_or(0, |x| *x),
                far,
            ),
            None => {
                let c = trunk.unwrap_or_else(|| centre(&w.ports.iter().collect::<Vec<_>>()));
                let xs: Vec<i64> = w.ports.iter().filter_map(|p| near(p, c)).collect();
                let (lo, hi) = (xs.iter().min(), xs.iter().max());
                (lo.map_or(c, |x| x - s), hi.map_or(c, |x| x + s))
            }
        };
        w.window = Window {
            drops,
            m4: planned(r, drops, trunk),
        };
    }
}

/// Whether wires `a` and `b` may share a track (`same`) or sit on next
/// tracks (module notes).
fn clear(r: &Rules, a: &Wire, b: &Wire, same: bool) -> bool {
    let (x, y) = (a.window.m4, b.window.m4);
    let gap = (y.0 - x.1).max(x.0 - y.1);
    gap >= r.m4_tip_space || (!same && gap <= -r.m4_run)
}

/// Whether wire `n` placed on the tracks `lanes` leaves its cells room
/// for their drops.
type CellsFit<'a> = &'a mut dyn FnMut(usize, &[Vec<usize>]) -> bool;

/// Place the wires `left` of one row onto `lanes` (each track's wires),
/// within `budget` placements (module notes): each wire's tracks those it
/// is clear on and its cells still fit (`cells_fit`), the wire with the
/// fewest first (the first in `left` among equals), on its lowest first.
fn pack(
    r: &Rules,
    ws: &[Wire],
    left: &mut Vec<usize>,
    lanes: &mut [Vec<usize>],
    (budget, cells_fit): (&mut usize, CellsFit),
) -> bool {
    let mut best: Option<(usize, Vec<usize>)> = None;
    for (i, &n) in left.iter().enumerate() {
        let mut ok = Vec::new();
        for j in ws[n].tracks.iter().copied() {
            let clear_of = |o: &usize, same| clear(r, &ws[n], &ws[*o], same);
            let adj = |k: usize| {
                lanes
                    .get(k)
                    .is_none_or(|l| l.iter().all(|o| clear_of(o, false)))
            };
            if !(lanes[j].iter().all(|o| clear_of(o, true)) && adj(j.wrapping_sub(1)) && adj(j + 1))
            {
                continue;
            }
            lanes[j].push(n);
            if cells_fit(n, lanes) {
                ok.push(j);
            }
            lanes[j].pop();
        }
        if best.as_ref().is_none_or(|b| ok.len() < b.1.len()) {
            best = Some((i, ok));
        }
    }
    let Some((i, ok)) = best else {
        return true;
    };
    let n = left.remove(i);
    for j in ok {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        lanes[j].push(n);
        if pack(r, ws, left, lanes, (&mut *budget, &mut *cells_fit)) {
            return true;
        }
        lanes[j].pop();
    }
    left.insert(i, n);
    false
}

/// The probe of one bit row's cells: whether the drops of every port of
/// stage `k` whose net has a track in `lanes` fit them, its cell alone
/// ([`grid_route::cell_fits`]), each answer kept.
struct Probe<'a> {
    r: &'a Rules,
    cols: &'a Columns,
    stages: &'a [Stage],
    grid: Grid,
    seen: BTreeMap<(usize, Vec<(String, usize)>), bool>,
}

impl Probe<'_> {
    fn fits(&mut self, k: usize, ws: &[Wire], lanes: &[Vec<usize>]) -> Result<bool, String> {
        let st = &self.stages[k];
        let row = st.bit * PLAN.len();
        let mut key = Vec::new();
        for (j, l) in lanes.iter().enumerate() {
            self.grid.lanes[row + j].nets = l.iter().map(|i| ws[*i].net.clone()).collect();
            key.extend((l.iter()).map(|i| (ws[*i].net.clone(), j)));
        }
        key.retain(|(n, _)| ws.iter().any(|w| w.net == *n && w.cells.contains(&k)));
        key.sort();
        if let Some(ok) = self.seen.get(&(k, key.clone())) {
            return Ok(*ok);
        }
        let cell = self.cols.cell(st.op);
        let pins: Vec<&String> = (cell.schematic.ports.iter())
            .filter(|p| key.iter().any(|(n, _)| *n == st.net(p)))
            .collect();
        let at = (self.cols, st, k);
        let ok = grid_route::cell_fits(self.r, &mut self.grid, at, pins, CELL_BUDGET)?;
        self.seen.insert((k, key), ok);
        Ok(ok)
    }
}

/// The most drops a probe's search places before it gives up.
const CELL_BUDGET: usize = 1 << 10;

/// The tracks of bit row `row`'s wires among `ws` with a track in
/// `tracks` (each track's wires).
fn row_lanes(ws: &[Wire], row: usize, tracks: &BTreeMap<String, usize>) -> Vec<Vec<usize>> {
    let mut on = vec![Vec::new(); PLAN.len()];
    for (i, w) in ws.iter().enumerate().filter(|(_, w)| w.row == row) {
        if let Some(j) = tracks.get(&w.net) {
            on[*j].push(i);
        }
    }
    on
}

/// Give grid nets `order[..]` their tracks in `out`, each kept only if
/// every cell its wires are in still fits, within `budget` (module notes).
fn place_grid(
    ws: &[Wire],
    order: &[(String, BTreeSet<usize>)],
    out: &mut BTreeMap<String, usize>,
    (probe, budget): (&mut Probe, &mut usize),
) -> Result<bool, String> {
    let Some((net, t)) = order.first() else {
        return Ok(true);
    };
    let own = PLAN.iter().position(|p| p == net).filter(|j| t.contains(j));
    let tries = own
        .into_iter()
        .chain(t.iter().copied().filter(|j| Some(*j) != own));
    for j in tries.collect::<Vec<_>>() {
        if out.values().any(|x| *x == j) || *budget == 0 {
            continue;
        }
        *budget -= 1;
        out.insert(net.clone(), j);
        let mut ok = true;
        for w in ws.iter().filter(|w| w.net == *net) {
            let on = row_lanes(ws, w.row, out);
            for k in &w.cells {
                ok = ok && probe.fits(*k, ws, &on)?;
            }
        }
        if ok && place_grid(ws, &order[1..], out, (&mut *probe, &mut *budget))? {
            return Ok(true);
        }
        out.remove(net);
    }
    Ok(false)
}

/// The grid nets' tracks (module notes).
fn grid_tracks(ws: &[Wire], probe: &mut Probe) -> Result<BTreeMap<String, usize>, String> {
    let mut reach: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for w in ws.iter().filter(|w| w.grid.is_some()) {
        let t = reach.entry(&w.net).or_insert_with(|| w.tracks.clone());
        t.retain(|x| w.tracks.contains(x));
    }
    let mut order: Vec<(String, BTreeSet<usize>)> =
        reach.into_iter().map(|(n, t)| (n.to_string(), t)).collect();
    order.sort_by_key(|(_, t)| t.len());
    let mut out = BTreeMap::new();
    let mut budget = BUDGET;
    match place_grid(ws, &order, &mut out, (probe, &mut budget))? {
        true => Ok(out),
        false => Err(format!(
            "grid nets {:?}: no tracks every cell's drops fit",
            order.iter().map(|o| &o.0).collect::<Vec<_>>()
        )),
    }
}

/// The plan of an irregular slice of `cols` placing `stages` (module
/// notes), or why there is none.
pub fn plan(r: &Rules, cols: &Columns, stages: &[Stage]) -> Result<Plan, String> {
    plan_mode(r, cols, stages, false)
}

pub(crate) fn plan_shared(r: &Rules, cols: &Columns, stages: &[Stage]) -> Result<Plan, String> {
    plan_mode(r, cols, stages, true)
}

fn plan_mode(r: &Rules, cols: &Columns, stages: &[Stage], share: bool) -> Result<Plan, String> {
    let mut ws = wires(r, cols, stages);
    let trunks = trunks(r, &ws, cols.width(), share)?;
    windows(r, &mut ws, &trunks);
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let windows: BTreeMap<(usize, String), Window> = (ws.iter())
        .map(|w| ((w.row, w.net.clone()), w.window))
        .collect();
    let mut probe = Probe {
        r,
        cols,
        stages,
        grid: Grid {
            lanes: vec![
                Lane {
                    nets: Vec::new(),
                    spine: None
                };
                rows * PLAN.len()
            ],
            drops: Vec::new(),
            width: cols.width(),
            height: rows as i64 * cols.height(),
            row_h: cols.height(),
            rails: Vec::new(),
            trunks: trunks.clone(),
            windows: windows.clone(),
        },
        seen: BTreeMap::new(),
    };
    let grid = grid_tracks(&ws, &mut probe)?;
    let mut lanes: Vec<Lane> = Vec::new();
    for row in 0..rows {
        let mine: Vec<usize> = (0..ws.len()).filter(|i| ws[*i].row == row).collect();
        let mut on = row_lanes(&ws, row, &grid);
        let mut order: Vec<usize> = mine.into_iter().filter(|i| ws[*i].grid.is_none()).collect();
        if let Some(i) = order.iter().find(|i| ws[**i].tracks.is_empty()) {
            return Err(format!(
                "{}: no track every port reaches in bit row {row}",
                ws[*i].net
            ));
        }
        order.sort_by_key(|i| {
            let w = &ws[*i];
            (
                w.tracks.len(),
                std::cmp::Reverse(w.window.m4.1 - w.window.m4.0),
            )
        });
        let mut err = None;
        let mut cells_fit = |n: usize, l: &[Vec<usize>]| {
            (ws[n].cells.iter()).all(|k| match probe.fits(*k, &ws, l) {
                Ok(ok) => ok,
                Err(e) => {
                    err.get_or_insert(e);
                    false
                }
            })
        };
        let mut budget = BUDGET;
        let packed = pack(
            r,
            &ws,
            &mut order.clone(),
            &mut on,
            (&mut budget, &mut cells_fit),
        );
        if let Some(e) = err {
            return Err(e);
        }
        if !packed {
            return Err(format!(
                "bit row {row}: its {} stage wires fit no {} M4 tracks beside its grid nets",
                order.len(),
                PLAN.len()
            ));
        }
        for l in on {
            let mut l: Vec<&Wire> = l.iter().map(|i| &ws[*i]).collect();
            l.sort_by_key(|w| (w.grid.is_none(), w.window.m4.0));
            lanes.push(Lane {
                spine: l.first().and_then(|w| w.grid),
                nets: l.iter().map(|w| w.net.clone()).collect(),
            });
        }
    }
    Ok(Plan {
        lanes,
        trunks,
        windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(net: &str, row: usize, ports: &[&[i64]], tracks: &[usize]) -> Wire {
        Wire {
            row,
            net: net.into(),
            ports: ports.iter().map(|p| p.to_vec()).collect(),
            cells: BTreeSet::new(),
            tracks: tracks.iter().copied().collect(),
            grid: side(net),
            window: Window {
                drops: (0, 0),
                m4: (0, 0),
            },
        }
    }

    /// The centre is the point nearest to every port (the lowest among
    /// equals); a net in two rows gets a trunk there on the M5 pitch, a
    /// second one two pitches off, a net of one row none.
    #[test]
    fn trunks_sit_nearest_their_ports() {
        let r = Rules::asap7();
        assert_eq!(centre(&[&vec![0, 40], &vec![200, 300]]), 40);
        assert_eq!(centre(&[&vec![0, 400], &vec![100, 300]]), 100);
        let p = r.m5_pitch;
        let ws = [
            wire("x_0h", 0, &[&[50 * p]], &[0]),
            wire("x_0h", 1, &[&[50 * p]], &[0]),
            wire("y_0h", 0, &[&[50 * p]], &[0]),
            wire("y_0h", 2, &[&[50 * p]], &[0]),
            wire("z_0h", 0, &[&[10 * p]], &[0]),
        ];
        let t = trunks(&r, &ws, 100 * p, false).expect("trunks");
        let xs: Vec<(&str, i64)> = t.iter().map(|t| (t.net.as_str(), t.x / p)).collect();
        assert_eq!(xs, [("x_0h", 50), ("y_0h", 52)]);
        assert!(
            trunks(&r, &ws, 3 * p, false)
                .unwrap_err()
                .contains("no free M5 track")
        );
        let ws_sep = [
            wire("a_0h", 0, &[&[50 * p]], &[0]),
            wire("a_0h", 1, &[&[50 * p]], &[0]),
            wire("b_0h", 3, &[&[50 * p]], &[0]),
            wire("b_0h", 4, &[&[50 * p]], &[0]),
            wire("c_0h", 2, &[&[50 * p]], &[0]),
            wire("c_0h", 3, &[&[50 * p]], &[0]),
        ];
        let ts = trunks(&r, &ws_sep, 100 * p, true).expect("shared trunks");
        let sxs: Vec<(&str, i64)> = ts.iter().map(|t| (t.net.as_str(), t.x / p)).collect();
        assert_eq!(sxs, [("a_0h", 50), ("b_0h", 50), ("c_0h", 52)]);
    }

    /// Windows: a stage wire's nearest columns to its trunk, `SLACK`
    /// columns on; a phase's from its spine to its farthest port's last
    /// column. Two wires share a track `m4_tip_space` apart; on next
    /// tracks they also may run side by side for `m4_run`, not less; the
    /// search puts overlapping wires on different tracks, the lowest
    /// first, and a budget of none places nothing.
    #[test]
    fn wires_pack_clear_of_each_other() {
        let r = Rules::asap7();
        let c = r.m3_track_pitch;
        let tr = [Trunk {
            net: "x_0h".into(),
            x: 100 * c,
        }];
        let mut ws = vec![
            wire("x_0h", 0, &[&[10 * c, 11 * c, 12 * c]], &[0, 1, 2]),
            wire("ph1", 0, &[&[2 * c, 5 * c], &[30 * c, 40 * c]], &[0, 1, 2]),
            wire("y_0h", 0, &[&[20 * c]], &[0, 1, 2]),
            wire("z_0h", 0, &[&[200 * c]], &[0]),
        ];
        windows(&r, &mut ws, &tr);
        assert_eq!(ws[0].window.drops, (12 * c - SLACK * c, 12 * c + SLACK * c));
        assert!(ws[0].window.m4.1 > 100 * c && ws[0].window.m4.0 < 9 * c);
        assert_eq!(ws[1].window.drops.1, 40 * c);
        assert!(!clear(&r, &ws[0], &ws[2], true) && clear(&r, &ws[0], &ws[3], true));
        assert!(clear(&r, &ws[0], &ws[2], false));
        let mut short = ws[2].clone();
        short.window.m4 = (ws[0].window.m4.1 - r.m4_run / 2, ws[0].window.m4.1 + 400);
        assert!(!clear(&r, &ws[0], &short, false));
        let mut lanes = vec![Vec::new(); 3];
        let mut yes = |_: usize, _: &[Vec<usize>]| true;
        let mut left = vec![0, 1, 2, 3];
        assert!(pack(&r, &ws, &mut left, &mut lanes, (&mut 64, &mut yes)));
        assert_eq!(lanes, [vec![3, 0], vec![1], vec![2]]);
        let mut lanes = vec![Vec::new(); 3];
        let mut left = vec![0, 1, 2, 3];
        assert!(!pack(&r, &ws, &mut left, &mut lanes, (&mut 0, &mut yes)));
    }
}

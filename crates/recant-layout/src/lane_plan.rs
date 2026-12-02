//! The M4 lanes of a slice of placed stage cells, row by row, from the
//! tracks each port's drops reach past its cell's own bridges ([`reach`]).
//!
//! **Port lanes** (#1013, [`port_lanes`]): a slice of one level gives each
//! port of its cell a lane of its own, the same in every row: the reached
//! tracks matched to the ports (augmenting paths, the ports with the
//! fewest tracks first). A net on the ports of several rows (the
//! broadcast select of #1086) is on that lane in each.
//!
//! **Level lanes** (#1083, [`level_lanes`]): a slice of several levels
//! gives each net of a bit row a lane its drops reach in every cell it is
//! in (the intersection of its ports' tracks). A grid net (`ph*`, `cl*`)
//! has a lane of its own, the same in every row (its M5 spine crosses
//! them all). A signal net lives from the first level it is in to the
//! last; nets whose lives do not overlap share a lane, left to right (a
//! wire between two levels, as the Toffoli's AND output into its XOR, has
//! one lane both cells reach; a wire of one level shares its lane with a
//! wire of another). A net in several bit rows (#1086) shares no lane, in
//! any of them: its M4 runs on to its M5 channel ([`crate::m5_channel`]).
//! The nets are placed the fewest tracks first, the
//! longest lived first among equals, each on a shared lane before an
//! empty one and the lowest track first, by a bounded backtracking
//! search: the same rows give the same lanes.

use std::collections::BTreeSet;

use crate::columns::Columns;
use crate::grid::{Grid, Lane, PLAN, Spine, flipped};
use crate::grid_route::{bridges, options};
use crate::rules::Rules;
use crate::schematic::{VDD, VSS};
use crate::slice_stage::Stage;

/// The most nets a lane search places before it gives up.
const BUDGET: usize = 1 << 20;

/// The lane of a grid net's spine side, by its name.
fn spine(net: &str) -> Option<Spine> {
    match () {
        _ if net.starts_with("ph") => Some(Spine::Left),
        _ if net.starts_with("cl") => Some(Spine::Right),
        _ => None,
    }
}

/// The ports of stage `st`'s cell (the rails left out) and the tracks
/// each one's drops reach past the cell's own bridges, the cell placed
/// alone, each drop on the port's own name.
pub fn reach(r: &Rules, cols: &Columns, st: &Stage) -> (Vec<String>, Vec<Vec<usize>>) {
    let (ports, tracks, _) = reach_as(r, cols, st, &|p| p.to_string());
    (ports, tracks)
}

/// The ports and tracks of [`reach`] with each drop on the net `name`
/// gives its port (the slice net, so a drop may run along its own net's
/// bridges at any level), and each port's drop columns that reach a
/// track (x from the cell's left edge).
pub type Reach = (Vec<String>, Vec<Vec<usize>>, Vec<Vec<i64>>);

/// [`Reach`] of stage `st`'s cell with each port's drops on `name(port)`.
pub fn reach_as(r: &Rules, cols: &Columns, st: &Stage, name: &dyn Fn(&str) -> String) -> Reach {
    let cell = cols.cell(st.op);
    let ports: Vec<String> = (cell.schematic.ports.iter())
        .filter(|p| *p != VSS && *p != VDD)
        .cloned()
        .collect();
    let alone = Stage {
        bit: 0,
        ..st.clone()
    };
    let b = bridges(cols, std::slice::from_ref(&alone));
    let lane = |net: &str| Lane {
        nets: vec![net.to_string()],
        spine: Some(Spine::Left),
    };
    let probe = Grid {
        lanes: (0..PLAN.len()).map(|_| lane("")).collect(),
        drops: Vec::new(),
        width: cols.width(),
        height: cols.height(),
        row_h: cols.height(),
        rails: Vec::new(),
        trunks: Vec::new(),
        windows: Default::default(),
    };
    let dx = cols.origin(&alone).0;
    let at = (0, dx, 0, flipped(st.level));
    let (mut reach, mut xs) = (Vec::new(), Vec::new());
    for p in &ports {
        let opts: Vec<Vec<i64>> = (0..PLAN.len())
            .map(|j| {
                let o = options(&probe, r, &b, cell, at, (p, &name(p), j));
                o.iter().map(|d| d.x - dx).collect()
            })
            .collect();
        reach.push((0..PLAN.len()).filter(|j| !opts[*j].is_empty()).collect());
        let mut x: Vec<i64> = opts.into_iter().flatten().collect();
        x.sort();
        x.dedup();
        xs.push(x);
    }
    (ports, reach, xs)
}

/// The port lanes of a one-level slice of `cols` placing `stages`, one
/// stage a row (module notes), or why there are none.
pub fn port_lanes(r: &Rules, cols: &Columns, stages: &[Stage]) -> Result<Vec<Lane>, String> {
    let level = stages.first().map_or(1, |s| s.level);
    if let Some(s) = stages.iter().find(|s| s.level != level) {
        return Err(format!(
            "{}: level {}, not {level}: an Op::{:?} slice places one level (more: not placed yet)",
            s.name, s.level, s.op
        ));
    }
    let (ports, reach) = reach(r, cols, &stages[0]);
    let rows: Vec<Vec<String>> = (stages.iter())
        .map(|st| ports.iter().map(|p| st.net(p)).collect())
        .collect();
    let mut order: Vec<usize> = (0..ports.len()).collect();
    order.sort_by_key(|i| reach[*i].len());
    let mut owner: Vec<Option<usize>> = vec![None; PLAN.len()];
    for i in order {
        let mut seen = vec![false; PLAN.len()];
        if !augment(i, &reach, &mut owner, &mut seen) {
            return Err(format!(
                "port {}: none of the tracks {:?} is free",
                ports[i], reach[i]
            ));
        }
    }
    Ok((0..rows.len())
        .flat_map(|row| {
            let (rows, ports) = (&rows, &ports);
            owner.iter().map(move |o| match o {
                None => Lane {
                    nets: Vec::new(),
                    spine: None,
                },
                Some(i) => Lane {
                    nets: vec![rows[row][*i].clone()],
                    spine: spine(&ports[*i]),
                },
            })
        })
        .collect())
}

/// Kuhn's augmenting path from port `i` over the tracks it `reach`es.
fn augment(i: usize, reach: &[Vec<usize>], owner: &mut [Option<usize>], seen: &mut [bool]) -> bool {
    for &j in &reach[i] {
        if seen[j] {
            continue;
        }
        seen[j] = true;
        if owner[j].is_none_or(|o| augment(o, reach, owner, seen)) {
            owner[j] = Some(i);
            return true;
        }
    }
    false
}

/// One net of a bit row: its name, the tracks every port of it reaches,
/// the first and last level it is in, and whether it is a grid net or a
/// net of other bit rows too (on an M5 channel).
#[derive(Debug, Clone)]
struct Net {
    name: String,
    tracks: BTreeSet<usize>,
    life: (usize, usize),
    grid: bool,
    cross: bool,
}

impl Net {
    /// Whether `self` may share a lane with `o`.
    fn shares(&self, o: &Net) -> bool {
        let alone = |n: &Net| n.grid || n.cross;
        !alone(self) && !alone(o) && (self.life.1 < o.life.0 || o.life.1 < self.life.0)
    }
}

/// The nets of the bit row `row` (its stages by level), in the order of
/// their first port, with what each port of each level reaches.
fn nets(row: &[&Stage], reach: &[(Vec<String>, Vec<Vec<usize>>)]) -> Vec<Net> {
    let mut out: Vec<Net> = Vec::new();
    for st in row {
        let (ports, tracks) = &reach[st.level - 1];
        for (p, t) in ports.iter().zip(tracks) {
            let name = st.net(p);
            let t: BTreeSet<usize> = t.iter().copied().collect();
            match out.iter_mut().find(|n| n.name == name) {
                Some(n) => {
                    n.tracks = n.tracks.intersection(&t).copied().collect();
                    n.life.1 = st.level;
                }
                None => out.push(Net {
                    grid: spine(&name).is_some(),
                    cross: false,
                    name,
                    tracks: t,
                    life: (st.level, st.level),
                }),
            }
        }
    }
    out
}

/// Place nets `order[i..]` onto `lanes` (each lane's nets), within
/// `budget` placements (module notes).
fn pack(nets: &[Net], order: &[usize], lanes: &mut [Vec<usize>], budget: &mut usize) -> bool {
    let Some(&n) = order.first() else {
        return true;
    };
    let fits = |l: &Vec<usize>| l.iter().all(|o| nets[n].shares(&nets[*o]));
    let mut tries: Vec<usize> = (nets[n].tracks.iter().copied())
        .filter(|j| fits(&lanes[*j]))
        .collect();
    tries.sort_by_key(|j| lanes[*j].is_empty());
    for j in tries {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        lanes[j].push(n);
        if pack(nets, &order[1..], lanes, budget) {
            return true;
        }
        lanes[j].pop();
    }
    false
}

/// The level lanes of a slice of several levels of `cols` placing
/// `stages` (module notes), or why there are none.
pub fn level_lanes(r: &Rules, cols: &Columns, stages: &[Stage]) -> Result<Vec<Lane>, String> {
    let top = cols.levels();
    let reached: Vec<(Vec<String>, Vec<Vec<usize>>)> = (1..=top)
        .map(|k| {
            (stages.iter().find(|s| s.level == k))
                .map(|st| reach(r, cols, st))
                .ok_or(format!("level {k}: no stage"))
        })
        .collect::<Result<_, _>>()?;
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let each: Vec<Vec<Net>> = (0..rows)
        .map(|bit| {
            let row: Vec<&Stage> = stages.iter().filter(|s| s.bit == bit).collect();
            nets(&row, &reached)
        })
        .collect();
    let mut out: Vec<Lane> = Vec::new();
    for (bit, mine) in each.iter().enumerate() {
        let mut nets = mine.clone();
        for n in nets.iter_mut().filter(|n| !n.grid) {
            n.cross = (each.iter().enumerate())
                .any(|(b, o)| b != bit && o.iter().any(|x| x.name == n.name));
        }
        if let Some(n) = nets.iter().find(|n| n.tracks.is_empty()) {
            return Err(format!(
                "{}: no track reached from every cell of levels {}–{} of bit row {bit}",
                n.name, n.life.0, n.life.1
            ));
        }
        let mut order: Vec<usize> = (0..nets.len()).collect();
        order.sort_by_key(|i| {
            let n = &nets[*i];
            (n.tracks.len(), std::cmp::Reverse(n.life.1 - n.life.0))
        });
        let mut lanes: Vec<Vec<usize>> = vec![Vec::new(); PLAN.len()];
        let mut budget = BUDGET;
        if !pack(&nets, &order, &mut lanes, &mut budget) {
            return Err(format!(
                "bit row {bit}: its {} nets fit no {} M4 tracks",
                nets.len(),
                PLAN.len()
            ));
        }
        for l in &mut lanes {
            l.sort_by_key(|i| nets[*i].life.0);
        }
        out.extend(lanes.iter().map(|l| Lane {
            nets: l.iter().map(|i| nets[*i].name.clone()).collect(),
            spine: l.first().and_then(|i| spine(&nets[*i].name)),
        }));
    }
    let grid = |b: usize| -> Vec<&Lane> {
        let row = &out[b * PLAN.len()..(b + 1) * PLAN.len()];
        row.iter().filter(|l| l.spine.is_some()).collect()
    };
    let wrong = (1..rows).find(|b| {
        (0..PLAN.len()).any(|j| {
            let (a, x) = (&out[j], &out[b * PLAN.len() + j]);
            (a.spine.is_some() || x.spine.is_some()) && a != x
        })
    });
    if let Some(b) = wrong {
        return Err(format!(
            "bit row {b}: its grid lanes {:?} are not row 0's {:?} (one M5 spine each)",
            grid(b),
            grid(0)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(name: &str, tracks: &[usize], life: (usize, usize)) -> Net {
        Net {
            name: name.into(),
            tracks: tracks.iter().copied().collect(),
            life,
            grid: spine(name).is_some(),
            cross: false,
        }
    }

    /// Nets of disjoint levels share a lane, the shared lane before an
    /// empty one, in either order; a net of both levels, a grid net, or a
    /// net of several bit rows keeps its lane; too few tracks, or too
    /// small a budget, place nothing.
    #[test]
    fn disjoint_lives_share_a_lane() {
        let nets = [
            net("ph1", &[0, 1], (1, 2)),
            net("g_0h", &[1, 2], (1, 2)),
            net("a_0h", &[1, 2, 3], (1, 1)),
            net("c_0h", &[2, 3], (2, 2)),
        ];
        let order = [0, 1, 2, 3];
        let mut lanes = vec![Vec::new(); 4];
        assert!(pack(&nets, &order, &mut lanes, &mut BUDGET.min(64)));
        assert_eq!(lanes, [vec![0], vec![1], vec![2, 3], vec![]]);
        let order = [0, 1, 3, 2];
        let mut lanes = vec![Vec::new(); 4];
        assert!(pack(&nets, &order, &mut lanes, &mut 64));
        assert_eq!(lanes, [vec![0], vec![1], vec![3, 2], vec![]]);
        assert!(!nets[0].shares(&nets[2]) && !nets[1].shares(&nets[2]));
        let tight = [net("ph1", &[1], (1, 2)), net("g_0h", &[1], (1, 2))];
        assert!(!pack(&tight, &[0, 1], &mut vec![Vec::new(); 4], &mut 64));
        let mut lanes = vec![Vec::new(); 4];
        assert!(!pack(&nets, &order, &mut lanes, &mut 2));
        // a net of several bit rows (on an M5 channel) shares no lane
        let mut cross = nets.clone();
        cross[3].cross = true;
        assert!(!cross[2].shares(&cross[3]) && !cross[3].shares(&cross[2]));
        let mut lanes = vec![Vec::new(); 4];
        assert!(pack(&cross, &order, &mut lanes, &mut 64));
        assert_eq!(lanes, [vec![0], vec![1], vec![3], vec![2]]);
    }
}

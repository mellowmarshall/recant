#![doc = "Independent checks of an emitted GDSII stream: DRC, connectivity, and LVS."]

use std::collections::{BTreeMap, BTreeSet};

use crate::drc_budget::DrcViolation;
use crate::r4lal::drc;
use crate::r4lal::extract::{Conductors, METAL, Mim, extract};
use crate::r4lal::gds_in::read_gds;
use crate::r4lal::htree::Plate;
use crate::r4lal::lvs;
use crate::r4lal::region::{RectIndex, grow, overlaps};
use crate::r4lal::spice_in::{FetNet, SpiceLib};
use crate::r4lal::tech::Tech;
use crate::shapes::Rect;

const EPS_OX_F_PER_UM: f64 = 3.9 * 8.854e-18;
const THIN_METAL_UM: f64 = 0.54;
const TOP_METAL_UM: f64 = 0.9;
const COUPLING_REACH_UM: f64 = 1.5;

#[doc = "A placed pin and the schematic net it must reach."]
#[derive(Clone, Debug)]
pub(crate) struct ExpectedPin {
    pub(crate) net: String,
    pub(crate) l: usize,
    pub(crate) x: i64,
    pub(crate) y: i64,
}

#[doc = "Result of checking one emitted macro."]
#[derive(Clone, Debug, Default)]
pub struct PhysicalCheck {
    #[doc = "Design-rule violations on the flattened polygons."]
    pub drc: Vec<DrcViolation>,
    #[doc = "Extraction findings such as floating gates, open cuts, or conflicting labels."]
    pub issues: Vec<String>,
    #[doc = "Schematic nets whose pins were traced through the polygons."]
    pub nets: usize,
    #[doc = "Placed pins traced through the polygons."]
    pub pins: usize,
    #[doc = "Extra disconnected pieces summed over all nets."]
    pub opens: usize,
    #[doc = "Polygon groups that touch more than one net."]
    pub shorts: usize,
    #[doc = "Transistors recognized in the polygons."]
    pub transistors: usize,
    #[doc = "MIM capacitors recognized in the polygons."]
    pub mim_caps: usize,
    #[doc = "First LVS mismatch, or `None` when layout and schematic are isomorphic."]
    pub lvs_error: Option<String>,
}

impl PhysicalCheck {
    #[doc = "True when DRC, extraction, connectivity, and LVS are all clean."]
    pub fn is_clean(&self) -> bool {
        self.drc.is_empty()
            && self.issues.is_empty()
            && self.opens == 0
            && self.shorts == 0
            && self.lvs_error.is_none()
    }

    #[doc = "One-line summary."]
    pub fn summary(&self) -> String {
        format!(
            "drc={} issues={} nets={} pins={} opens={} shorts={} transistors={} mim={} lvs={}",
            self.drc.len(),
            self.issues.len(),
            self.nets,
            self.pins,
            self.opens,
            self.shorts,
            self.transistors,
            self.mim_caps,
            self.lvs_error.as_deref().unwrap_or("match")
        )
    }
}

pub(crate) struct Checked {
    pub(crate) report: PhysicalCheck,
    pub(crate) anti_f: BTreeMap<String, f64>,
}

fn trace(wires: &Conductors, pins: &[ExpectedPin], out: &mut PhysicalCheck) {
    let index: Vec<RectIndex<'_>> = (0..5)
        .map(|l| RectIndex::new(&wires.rects[METAL + l]))
        .collect();
    let mut groups: BTreeMap<&str, BTreeSet<Option<usize>>> = BTreeMap::new();
    let mut owners: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
    for p in pins {
        let hit = index[p.l].near(&Rect::new(p.x, p.y, p.x, p.y));
        let id = hit.first().map(|&i| wires.net[METAL + p.l][i]);
        groups.entry(&p.net).or_default().insert(id);
        if let Some(id) = id {
            owners.entry(id).or_default().insert(&p.net);
        }
    }
    out.nets = groups.len();
    out.pins = pins.len();
    out.opens = groups.values().map(|g| g.len() - 1).sum::<usize>()
        + groups.values().filter(|g| g.contains(&None)).count();
    out.shorts = owners.values().filter(|o| o.len() > 1).count();
}

fn anti_phase_coupling(t: &Tech, wires: &Conductors, phase: &[Option<usize>]) -> Vec<f64> {
    let mut out = vec![0.0; phase.len()];
    let um = t.rules.um(1);
    let reach = (COUPLING_REACH_UM / um) as i64;
    for l in 0..5 {
        let thick = if l == 4 { TOP_METAL_UM } else { THIN_METAL_UM };
        let (rects, nets) = (&wires.rects[METAL + l], &wires.net[METAL + l]);
        let ix = RectIndex::new(rects);
        for (i, a) in rects.iter().enumerate() {
            let zone = grow(a, reach);
            let near = ix.near(&zone);
            for &j in near.iter().filter(|&&j| j > i) {
                let (Some(p), Some(q)) = (phase[nets[i]], phase[nets[j]]) else {
                    continue;
                };
                let b = &rects[j];
                let gap_x = (b.x0 - a.x1).max(a.x0 - b.x1);
                let gap_y = (b.y0 - a.y1).max(a.y0 - b.y1);
                let (gap, run) = match (gap_x > 0, gap_y > 0) {
                    (true, false) => (gap_x, -gap_y),
                    (false, true) => (gap_y, -gap_x),
                    _ => continue,
                };
                if (p + 2) % 4 != q || gap > reach {
                    continue;
                }
                let between = if gap_x > 0 {
                    Rect::new(
                        a.x1.min(b.x1),
                        a.y0.max(b.y0),
                        a.x0.max(b.x0),
                        a.y1.min(b.y1),
                    )
                } else {
                    Rect::new(
                        a.x0.max(b.x0),
                        a.y1.min(b.y1),
                        a.x1.min(b.x1),
                        a.y0.max(b.y0),
                    )
                };
                let shielded = near
                    .iter()
                    .any(|&k| k != i && k != j && overlaps(&rects[k], &between));
                if !shielded {
                    let c = EPS_OX_F_PER_UM * thick * (run as f64 * um) / (gap as f64 * um);
                    out[nets[i]] += c;
                    out[nets[j]] += c;
                }
            }
        }
    }
    out
}

fn check_ballast(mims: &[Mim], names: &[String], plates: &[Plate]) -> Vec<String> {
    let mut got: Vec<(String, String, i64)> = mims
        .iter()
        .map(|m| (names[m.top].clone(), names[m.bottom].clone(), m.area_du2))
        .collect();
    let mut want: Vec<(String, String, i64)> = plates
        .iter()
        .map(|p| (format!("p{}", p.phase), "vss".into(), p.width * p.height))
        .collect();
    got.sort();
    want.sort();
    if got == want {
        return Vec::new();
    }
    vec![format!(
        "MIM ballast {got:?} differs from the drawn plan {want:?}"
    )]
}

#[doc = "Move labels that are not schematic ports out of the port list and return them."]
fn split_wire_labels(graph: &mut FetNet, ports: &[(String, usize)]) -> Vec<(String, usize)> {
    let known: BTreeSet<&str> = ports.iter().map(|p| p.0.as_str()).collect();
    let all = std::mem::take(&mut graph.ports);
    let (ports, wires) = all.into_iter().partition(|p| known.contains(p.0.as_str()));
    graph.ports = ports;
    wires
}

#[doc = "What an emitted macro must contain."]
pub(crate) struct Expected<'a> {
    pub(crate) schematic: &'a str,
    pub(crate) pins: &'a [ExpectedPin],
    pub(crate) plates: &'a [Plate],
}

#[doc = "Read back a GDSII stream and check it against the schematic, placed pins, and ballast plan."]
pub(crate) fn check_gds(
    t: &Tech,
    gds: &[u8],
    top: &str,
    expected: &Expected<'_>,
    phase_of: impl Fn(&str) -> Option<usize>,
) -> Result<Checked, String> {
    let file = read_gds(gds, t.rules.dbu)?;
    let mut flat = file.flatten(top)?;
    flat.labels = file.cell(top)?.labels.clone();
    let mut got = extract(t, &flat)?;
    let mut report = PhysicalCheck {
        drc: drc::check(t, &flat),
        issues: got.issues.clone(),
        transistors: got.graph.fets.len(),
        mim_caps: got.mims.len(),
        ..PhysicalCheck::default()
    };
    report
        .issues
        .extend(check_ballast(&got.mims, &got.graph.nets, expected.plates));
    trace(&got.wires, expected.pins, &mut report);
    let want = SpiceLib::parse(expected.schematic)?.flatten(top)?;
    let labels = split_wire_labels(&mut got.graph, &want.ports);
    let mut anti_f = BTreeMap::new();
    match lvs::compare(&got.graph, &want) {
        Ok(map) => {
            for (name, n) in &labels {
                let on = &want.nets[map[*n]];
                if on != name {
                    let what = format!("label {name:?} is on wire {on:?}");
                    report.issues.push(what);
                }
            }
            let phase: Vec<Option<usize>> = map.iter().map(|&m| phase_of(&want.nets[m])).collect();
            let anti = anti_phase_coupling(t, &got.wires, &phase);
            for (m, c) in map.iter().zip(anti) {
                anti_f.insert(want.nets[*m].clone(), c);
            }
        }
        Err(e) => report.lvs_error = Some(e),
    }
    Ok(Checked { report, anti_f })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gf180_rules::Gf180Rules;

    #[test]
    fn anti_phase_coupling_matches_a_parallel_plate_and_shields_block_it() {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        let bar = |x: i64| Rect::new(x, 0, x + 400, 20_000);
        let mut wires = Conductors {
            rects: Default::default(),
            net: Default::default(),
        };
        let top = METAL + 4;
        wires.rects[top] = vec![bar(0), bar(600)];
        wires.net[top] = vec![0, 1];
        let phases = [Some(0), Some(2), None];
        let got = anti_phase_coupling(&t, &wires, &phases);
        let want = EPS_OX_F_PER_UM * TOP_METAL_UM * 100.0;
        assert!((got[0] - want).abs() < 1e-20 && (got[1] - want).abs() < 1e-20);
        let quadrature = [Some(0), Some(1), None];
        assert_eq!(anti_phase_coupling(&t, &wires, &quadrature), [0.0; 3]);
        wires.rects[top].push(Rect::new(450, 0, 550, 20_000));
        wires.net[top].push(2);
        assert_eq!(anti_phase_coupling(&t, &wires, &phases), [0.0; 3]);
    }
}

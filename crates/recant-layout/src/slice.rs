//! The 8-level 2LAL slice of issue #1003 (#39 slice 1, Gate G1): a
//! [`recant_spice::lal2_chain::Chain`] of [`Op::Buf`] latch-pair stages,
//! one per level 1..=8, each the placed [`Cell::Latch`] of #320 (20 CPP ×
//! 4 rows, 24 FETs), abutted left to right (the even levels' upside down,
//! [`grid::flipped`]), 192 FETs in all, on the power-clock grid of
//! [`crate::grid`].
//!
//! **Rotation.** The latch cell is the stage of level [`ACT`]: its forward
//! gate on `φ_1` enabled by `φ_0`, its reverse gate on `φ_3` enabled by
//! `φ_4`, its clamps `č_1` (`cl1`) and `č_3`. The stage of level `k` is the
//! same cell with every phase port `ph<j>`/`cl<j>` on the slice net
//! `ph<(j + k − 1) mod 8>`/`cl<…>` ([`Stage::net`]); over the 8 levels each
//! of `φ[7:0]` and `č[7:0]` reaches 4 and 2 cells. Its data ports go to the
//! chain's signals: `a` to the forward input, `r` to the reverse input (the
//! Bennett copy one level up), `q` to the stage's own wires, `f`/`rv` to
//! its gates' outputs ([`internals`]).
//!
//! **Refusals.** Only latch-pair buffer stages are placed: any other
//! function, a gated stage, a link, or a chain without exactly one stage
//! per level 1..=8 is refused by name ([`stages`]).

use recant_spice::asap7::Flavor;
use recant_spice::clocks::{self, TICKS};
use recant_spice::lal2;
use recant_spice::lal2_chain::{Chain, Kind, Op, Signal, internals, polarity, wire};
use recant_spice::s2lal::{ACT, Cell};

use crate::geometry::Site;
use crate::grid::{self, Grid};
use crate::rules::Rules;
use crate::schematic::{Fet, Schematic, VDD, VSS};
use crate::shapes::{Layout, Rect};
use crate::{Generated, generate_placed};

/// The levels of the slice.
pub const LEVELS: usize = 8;

/// The signal of level `k` of [`chain`].
pub fn signal(k: usize) -> String {
    format!("s{k}_")
}

/// The 8-level buffer chain over the data `bits` (wave −1 first): `s0_`
/// driven at level 0, the stages `s1_ … s8_` (each reading the stage
/// before, its reverse gate the stage after), and `s9_` driven at level 9
/// (the last stage's Bennett copy).
pub fn chain(bits: &[bool]) -> Chain {
    let values: Vec<Option<bool>> = bits.iter().map(|b| Some(*b)).collect();
    let mut signals = Vec::new();
    for k in 0..=LEVELS + 1 {
        let kind = if k == 0 || k == LEVELS + 1 {
            Kind::Driven
        } else {
            Kind::Stage {
                op: Op::Buf,
                fwd: vec![signal(k - 1)],
                rev: vec![signal(k + 1)],
                gated: None,
            }
        };
        signals.push(Signal {
            name: signal(k),
            level: k as isize,
            kind,
            values: values.clone(),
        });
    }
    Chain {
        signals,
        cycles: bits.len().saturating_sub(1),
        ..Chain::default()
    }
}

/// One placed stage: the chain signal it drives, its level, and its
/// forward and reverse inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The signal (wire base).
    pub name: String,
    /// The level, 1..=8.
    pub level: usize,
    /// The forward input (possibly `~x`).
    pub fwd: String,
    /// The reverse input (possibly `~x`).
    pub rev: String,
}

impl Stage {
    /// The slice net on the latch cell's port `port`.
    pub fn net(&self, port: &str) -> String {
        let rot = |j: &str| (j.parse::<usize>().unwrap_or(0) + self.level + TICKS - ACT) % TICKS;
        if let Some(j) = port.strip_prefix("ph") {
            return clocks::hat(rot(j));
        }
        if let Some(j) = port.strip_prefix("cl") {
            return lal2::clamp(rot(j));
        }
        let Some(base) = port.strip_suffix('h') else {
            return port.to_string();
        };
        let (pre, l) = base.split_at(base.len() - 1);
        let l: u8 = l.parse().unwrap_or(0);
        let input = |x: &str| {
            let (s, inv) = polarity(x);
            wire(s, l ^ u8::from(inv))
        };
        let [f, v] = internals(&self.name);
        match pre {
            "a" => input(&self.fwd),
            "r" => input(&self.rev),
            "q" => wire(&self.name, l),
            "f" => wire(&f, l),
            "rv" => wire(&v, l),
            _ => port.to_string(),
        }
    }

    /// The unit tap node of the rail `rail` (`<rail>_<unit>`, as
    /// [`Chain::build`] names it).
    pub fn tap(&self, rail: &str) -> String {
        format!("{rail}_{}", self.name)
    }
}

/// The stages of `chain`, by level, or why it cannot be placed.
pub fn stages(chain: &Chain) -> Result<Vec<Stage>, String> {
    let mut out: Vec<Stage> = Vec::new();
    for s in &chain.signals {
        let (op, fwd, rev, gated) = match &s.kind {
            Kind::Driven => continue,
            Kind::Link { .. } => return Err(format!("{}: a link, not a latch pair", s.name)),
            Kind::Stage {
                op,
                fwd,
                rev,
                gated,
            } => (op, fwd, rev, gated),
        };
        if *op != Op::Buf {
            return Err(format!(
                "{}: {op:?} stage refused: the slice places Op::Buf latch pairs only",
                s.name
            ));
        }
        if gated.is_some() {
            return Err(format!("{}: gated clocks refused", s.name));
        }
        let level = usize::try_from(s.level)
            .ok()
            .filter(|k| (1..=LEVELS).contains(k))
            .ok_or(format!(
                "{}: level {} outside 1..={LEVELS}",
                s.name, s.level
            ))?;
        if out.iter().any(|x| x.level == level) {
            return Err(format!("{}: a second stage at level {level}", s.name));
        }
        out.push(Stage {
            name: s.name.clone(),
            level,
            fwd: fwd[0].clone(),
            rev: rev[0].clone(),
        });
    }
    if out.len() != LEVELS {
        return Err(format!(
            "{} stages, not one per level 1..={LEVELS}",
            out.len()
        ));
    }
    out.sort_by_key(|s| s.level);
    Ok(out)
}

/// The placed slice.
#[derive(Debug, Clone)]
pub struct Slice {
    /// The placed latch cell every stage copies.
    pub cell: Generated,
    /// The stages, left to right.
    pub stages: Vec<Stage>,
    /// The flat reference schematic (LVS).
    pub schematic: Schematic,
    /// The grid: pin drops, M4 tracks, M5 spines, straps.
    pub grid: Grid,
}

impl Slice {
    /// Place `chain` in `flavor` under `r`.
    pub fn new(r: &Rules, chain: &Chain, flavor: Flavor) -> Result<Slice, String> {
        let stages = stages(chain)?;
        let cell = generate_placed(r, Cell::Latch, flavor)?;
        let schematic = flat(&cell.schematic, &stages, flavor);
        let grid = grid::route(r, &cell, &stages)?;
        Ok(Slice {
            cell,
            stages,
            schematic,
            grid,
        })
    }

    /// The x of stage `k`'s cell origin.
    pub fn origin(&self, k: usize) -> i64 {
        k as i64 * self.cell.layout.width
    }

    /// The stage whose cell holds `x` (database units).
    pub fn stage_at(&self, x: i64) -> Option<&Stage> {
        usize::try_from(x.div_euclid(self.cell.layout.width))
            .ok()
            .and_then(|k| self.stages.get(k))
    }

    /// The flat layout: the cells (with their rail labels only) and the
    /// grid's shapes and labels.
    pub fn layout(&self, r: &Rules) -> Layout {
        let c = &self.cell.layout;
        let mut out = Layout {
            name: self.schematic.name.clone(),
            width: self.origin(self.stages.len()),
            height: c.height,
            ..Layout::default()
        };
        for (k, st) in self.stages.iter().enumerate() {
            let (dx, flip) = (self.origin(k), grid::flipped(st.level));
            let put = |x: &Rect| grid::place(x, dx, flip, c.height);
            out.rects.extend(c.rects.iter().map(|(l, x)| (*l, put(x))));
            out.labels.extend(
                (c.labels.iter())
                    .filter(|l| l.layer == r.layers.m1_pin)
                    .map(|l| crate::shapes::Label {
                        x: l.x + dx,
                        y: if flip { c.height - l.y } else { l.y },
                        ..l.clone()
                    }),
            );
        }
        let (rects, labels) = self.grid.shapes(r);
        out.rects.extend(rects);
        out.labels.extend(labels);
        out
    }

    /// The schematic's devices where the layout puts them, for naming the
    /// extracted nets ([`crate::geometry::map_nets`]).
    pub fn sites(&self, r: &Rules) -> Vec<Site> {
        let um = |k: usize| r.dbu.nm(self.origin(k)) * 1e-3;
        let mut out = Vec::new();
        for (k, st) in self.stages.iter().enumerate() {
            out.extend(self.cell.sites(r).into_iter().map(|s| Site {
                x: s.x + um(k),
                g: st.net(&s.g),
                sd: [st.net(&s.sd[0]), st.net(&s.sd[1])],
                ..s
            }));
        }
        out
    }
}

/// The flat schematic of `stages`, each a copy of `cell` with its ports
/// on the slice nets; the ports are the labelled nets: every chain wire,
/// the 16 grid nets and the rails.
pub fn flat(cell: &Schematic, stages: &[Stage], flavor: Flavor) -> Schematic {
    let mut fets = Vec::new();
    let mut ports: Vec<String> = Vec::new();
    for st in stages {
        fets.extend(cell.fets.iter().map(|f| Fet {
            nmos: f.nmos,
            d: st.net(&f.d),
            g: st.net(&f.g),
            s: st.net(&f.s),
        }));
        for p in &cell.ports {
            let n = st.net(p);
            if n != VSS && n != VDD && !ports.contains(&n) {
                ports.push(n);
            }
        }
    }
    ports.sort();
    ports.extend([VSS.to_string(), VDD.to_string()]);
    Schematic {
        name: format!("lal2_slice{}_{}", stages.len(), flavor.suffix()).to_ascii_lowercase(),
        fets,
        ports,
        flavor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::devices::{Device, Pair};

    fn pair() -> Pair {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    /// The chain is valid, and a stage of any other function, a gated
    /// stage or a missing level is refused by name.
    #[test]
    fn refuses_what_is_not_a_buffer_chain() {
        let c = chain(&[true, false, true, true]);
        assert_eq!(c.check(), Ok(()));
        assert_eq!(stages(&c).expect("stages").len(), LEVELS);
        let mut and = c.clone();
        if let Kind::Stage { op, fwd, rev, .. } = &mut and.signals[3].kind {
            *op = Op::And;
            fwd.push(signal(1));
            rev.push(signal(3));
        }
        let e = stages(&and).unwrap_err();
        assert!(
            e.contains("s3_") && e.contains("And") && e.contains("Op::Buf"),
            "{e}"
        );
        let mut gated = c.clone();
        if let Kind::Stage { gated: g, .. } = &mut gated.signals[2].kind {
            *g = Some(["x".into(), "y".into()]);
        }
        assert!(stages(&gated).unwrap_err().contains("gated"));
        let mut short = c;
        short.signals.remove(4);
        assert!(stages(&short).unwrap_err().contains("7 stages"));
    }

    /// Each level rotates the latch cell's phase ports, so the flat
    /// schematic is the chain's own netlist: every FET of `Chain::build`
    /// (its rail taps back on the rails), and every phase and clamp reached
    /// by 4 and 2 stages.
    #[test]
    fn rotation_gives_the_chains_netlist() {
        let st = stages(&chain(&[true, false])).expect("stages");
        let s8 = &st[7];
        assert_eq!(
            ["ph0", "ph1", "ph3", "ph4", "cl1", "cl3"].map(|p| s8.net(p)),
            ["ph7", "ph0", "ph2", "ph3", "cl0", "cl2"]
        );
        assert_eq!(
            ["a0h", "r1h", "q0h", "rv1h"].map(|p| st[2].net(p)),
            ["s2_0h", "s4_1h", "s3_0h", "s3_v1h"]
        );
        let r = Rules::asap7();
        let cell = Schematic::lal2(&r, Cell::Latch, Flavor::Sram);
        let flat = flat(&cell, &st, Flavor::Sram);
        assert_eq!(flat.fets.len(), 192);
        let c = chain(&[true, false]);
        let b = c.build(&pair(), None);
        let untap = |x: &str| {
            let x = st.iter().fold(x.to_string(), |x, s| {
                x.strip_suffix(&format!("_{}", s.name))
                    .map_or(x.clone(), String::from)
            });
            if x == "0" { VSS.to_string() } else { x }
        };
        let mut want: Vec<(bool, String, String, String)> = b
            .netlist
            .devices()
            .iter()
            .map(|[d, g, s, bd]| (bd == "0", untap(d), untap(g), untap(s)))
            .collect();
        let mut got: Vec<_> = flat
            .fets
            .iter()
            .map(|f| (f.nmos, f.d.clone(), f.g.clone(), f.s.clone()))
            .collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
        for i in 0..TICKS {
            let users = |n: String| {
                st.iter()
                    .filter(|s| cell.ports.iter().any(|p| s.net(p) == n))
                    .count()
            };
            assert_eq!(
                (users(clocks::hat(i)), users(lal2::clamp(i))),
                (4, 2),
                "{i}"
            );
        }
        assert_eq!(flat.ports.len(), 20 + 16 + 2);
    }
}

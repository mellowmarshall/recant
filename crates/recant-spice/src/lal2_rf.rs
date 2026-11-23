//! One 2LAL register-file row (issue #20): [`BITS`] retention rings of
//! #274 as the cells, the ring's link-swap write port shared by the row,
//! and a gate-coupled read, as a [`crate::lal2_chain`].
//!
//! - **Cells.** Ring `k` is [`ring::STAGES`] buffer stages `r<k>s<j>`, the
//!   first reading the link port `r<k>in` (level −1), the last's reverse
//!   gate the port `r<k>out` (level 8).
//! - **Write.** In a write cycle `w` the row's controls join each port to
//!   its ideal driver ([`ring::SWITCH_TICKS`]: `wa` from tick 6 of cycle
//!   `w − 1` to tick 6 of cycle `w`, `wb` from tick 7 to tick 7), while
//!   both sides rest: `r<k>in` takes the new value and `r<k>out` the old
//!   one, which the last stage's reverse gate takes back (the swap of
//!   #274, now any number of times).
//! - **Read.** A latch-pair stage of level 1 whose forward gate's T-gates
//!   are gated by the ring node `S_0` and pass the read clock `rd1` (a
//!   gated `φ1` that pulses only in read cycles) onto the bit line
//!   `bl<k>`; its reverse gate on `rd3` (a gated `φ3`) reads `S_2`, the
//!   ring's own Bennett copy of the bit, and takes the bit line back. There
//!   is no conductive path from the ring: its nodes only drive the read
//!   gates' inputs. A plain gate would not do: its output falls one tick too
//!   early for any stage to read it (the rule of #274's ring), and a sense
//!   stage on it strands its charge. Each bit line has the stage wire and
//!   one stage load (a sense stage on `φ2`).
//!
//! Energies ([`Ops`]): a hold cycle's net energy over the row's bits; a
//! write's and a read's net energy above the hold energy, over the cycles
//! they touch (`w − 1` and `w`; `r`), per row of [`BITS`], split by where
//! it goes ([`GROUPS`]). Two effects make these small, and at some points
//! negative (both measured per unit, deterministic):
//!
//! - In a write, the ideal drivers carry the port load that `S_7` and
//!   `S_0` carry in a hold cycle: the ring stages take less energy and the
//!   write port more.
//! - Outside the reads the bit line rests with both wires at 0 (no value),
//!   so the pass PMOSes of the sense stage on it, each gated by the other
//!   wire, conduct and its outputs follow its clock part way: a hold cycle
//!   costs the sense stage more than a read cycle does. A real reader of
//!   the bit line has the same problem unless its clock is gated too.

use crate::clocks::Timing;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal, Wave};
use crate::lal2_chain_run::Outcome;
use crate::lal2_ring as ring;

/// Bits in the row.
pub const BITS: usize = 4;

/// The ring stage the read port reads.
pub const READ_STAGE: usize = 0;

/// The phase of the read clock (the stage after [`READ_STAGE`]).
pub const READ_PH: usize = READ_STAGE + 1;

/// Cycles of a run.
pub const CYCLES: usize = 14;

/// The write cycles and the values written.
pub const WRITES: [(usize, [bool; BITS]); 2] = [
    (4, [false, true, false, true]),
    (9, [true, false, true, false]),
];

/// The read cycles.
pub const READS: [usize; 2] = [6, 11];

/// The read port's gated clocks: its forward gate's (`φ1`) and its reverse
/// gate's (`φ3`).
pub const READ_CLOCKS: [&str; 2] = ["rd1", "rd3"];

/// Ring `k`'s stage `j` signal.
pub fn stage(k: usize, j: usize) -> String {
    ring::signal(k, j)
}

/// Ring `k`'s ports `(in, out)` and drivers `(new, old)`.
fn ports(k: usize) -> [String; 4] {
    [
        format!("r{k}in_"),
        format!("r{k}out_"),
        format!("r{k}di_"),
        format!("r{k}do_"),
    ]
}

/// Bit line `k`.
pub fn bit_line(k: usize) -> String {
    format!("bl{k}_")
}

/// The value held by bit `k` in wave `c` (wave −1 included): the last
/// write at or before `c`, before the first the complement of the first.
pub fn held(k: usize, c: isize) -> bool {
    let mut v = !WRITES[0].1[k];
    for (w, x) in WRITES {
        if w as isize <= c {
            v = x[k];
        }
    }
    v
}

/// The cycles each operation touches: hold reference cycles (from cycle
/// 1, touched by no write or read), each write's, each read's.
pub fn spans() -> (Vec<usize>, Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let writes: Vec<Vec<usize>> = WRITES.iter().map(|w| vec![w.0 - 1, w.0]).collect();
    let reads: Vec<Vec<usize>> = READS.iter().map(|&r| vec![r]).collect();
    let busy: Vec<usize> = writes.iter().chain(&reads).flatten().copied().collect();
    let hold = (1..CYCLES).filter(|c| !busy.contains(c)).collect();
    (hold, writes, reads)
}

/// The row over [`CYCLES`] cycles at `t` (the control windows need the
/// tick).
pub fn chain(t: &Timing) -> Chain {
    let waves: Vec<isize> = (-1..=CYCLES as isize).collect();
    let mut signals = Vec::new();
    let n = ring::STAGES;
    for k in 0..BITS {
        let [inp, out, di, dout] = ports(k);
        let h = |c: isize| Some(held(k, c));
        let at =
            |f: &dyn Fn(isize) -> Option<bool>| waves.iter().map(|&c| f(c)).collect::<Vec<_>>();
        let writes = |c: isize| WRITES.iter().any(|w| w.0 as isize == c);
        signals.push(Signal {
            name: di.clone(),
            level: -1,
            kind: Kind::Driven,
            values: at(&|c| if writes(c) { h(c) } else { None }),
        });
        signals.push(Signal {
            name: dout.clone(),
            level: n as isize,
            kind: Kind::Driven,
            values: at(&|c| if writes(c + 1) { h(c) } else { None }),
        });
        let link = |name: &str, level: isize, ring: String, driver: &str, ctl: &str| Signal {
            name: name.into(),
            level,
            kind: Kind::Link {
                ring,
                driver: driver.into(),
                ctl: ctl.into(),
            },
            values: at(&h),
        };
        signals.push(link(&inp, -1, stage(k, n - 1), &di, ring::WRITE_IN));
        signals.push(link(&out, n as isize, stage(k, 0), &dout, ring::WRITE_OUT));
        for j in 0..n {
            let [(f, _), (r, _)] = ring::feeds(n, j);
            let base = |x: ring::Feed| match x {
                ring::Feed::Stage(i) => stage(k, i),
                ring::Feed::In => inp.clone(),
                ring::Feed::Out => out.clone(),
            };
            signals.push(Signal {
                name: stage(k, j),
                level: j as isize,
                kind: Kind::Stage {
                    op: Op::Buf,
                    fwd: vec![base(f)],
                    rev: vec![base(r)],
                    gated: None,
                },
                values: at(&h),
            });
        }
        signals.push(Signal {
            name: bit_line(k),
            level: READ_PH as isize,
            kind: Kind::Stage {
                op: Op::Buf,
                fwd: vec![stage(k, READ_STAGE)],
                rev: vec![stage(k, READ_STAGE + 2)],
                gated: Some(READ_CLOCKS.map(String::from)),
            },
            values: at(&|c| {
                if READS.contains(&(c.max(0) as usize)) && c >= 0 {
                    h(c)
                } else {
                    None
                }
            }),
        });
    }
    let loads = (0..BITS)
        .map(|k| Load {
            from: bit_line(k),
            ph: READ_PH + 1,
        })
        .collect();
    let mut extras = Vec::new();
    for (ctl, tick) in [ring::WRITE_IN, ring::WRITE_OUT]
        .iter()
        .zip(ring::SWITCH_TICKS)
    {
        let windows: Vec<(f64, f64)> = WRITES
            .iter()
            .map(|w| {
                let edge = |c: usize| c as f64 * t.cycle() + tick as f64 * t.tick();
                (edge(w.0 - 1), edge(w.0))
            })
            .collect();
        for invert in [false, true] {
            let name = if invert {
                format!("{ctl}b")
            } else {
                ctl.to_string()
            };
            extras.push((
                name,
                Wave::Windows {
                    windows: windows.clone(),
                    invert,
                },
            ));
        }
    }
    for (name, ph) in READ_CLOCKS.iter().zip([READ_PH, READ_PH + 2]) {
        extras.push((
            name.to_string(),
            Wave::Gated {
                ph,
                cycles: READS.to_vec(),
            },
        ));
    }
    Chain {
        signals,
        loads,
        extras,
        cycles: CYCLES,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// The groups an operation's energy is split into: the ring stages' taps,
/// the read stages' taps (their gated clocks included), the stage loads'
/// taps, the write port's sources (controls and drivers), the supply.
pub const GROUPS: [&str; 5] = [
    "ring stages",
    "read stages",
    "loads",
    "write port",
    "supply",
];

/// The energy of each of [`GROUPS`] in cycle `c` (from 1), joules; their
/// sum is every source's energy in the cycle.
pub fn groups(o: &Outcome, c: usize) -> [f64; 5] {
    let taps = |p: &str| -> f64 {
        let u = o.units.iter().filter(|u| u.0.starts_with(p));
        u.map(|u| u.1.by_cycle[c - 1][1]).sum()
    };
    let e = &o.by_cycle[c - 1];
    [taps("r"), taps("bl"), e.loads, e.extra, e.supply]
}

/// The row's operation energies from a run, joules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ops {
    /// Per held bit per cycle.
    pub hold_bit: f64,
    /// Per write of the row, each write.
    pub write: [f64; 2],
    /// Per read of the row, each read.
    pub read: [f64; 2],
    /// A write's energy above hold, per group ([`GROUPS`]), the mean of
    /// the writes.
    pub write_groups: [f64; 5],
    /// A read's energy above hold, per group, the mean of the reads.
    pub read_groups: [f64; 5],
    /// Per bit, the read node's worst tracking in the read cycles and in
    /// the hold cycles, fraction of `Vdd`.
    pub node: [[f64; 2]; BITS],
}

impl Ops {
    /// The energies of `o` (its per-cycle values start at cycle 1).
    pub fn of(o: &Outcome) -> Ops {
        let (hold, writes, reads) = spans();
        let per = o.per_cycle();
        let e = |c: usize| per[c - 1];
        let mean = |cs: &[usize], f: &dyn Fn(usize) -> f64| {
            cs.iter().map(|&c| f(c)).sum::<f64>() / cs.len() as f64
        };
        let h = mean(&hold, &e);
        let above = |s: &Vec<usize>| s.iter().map(|&c| e(c) - h).sum::<f64>();
        let split = |ops: &[Vec<usize>]| {
            let mut g = [0.0; 5];
            for (k, x) in g.iter_mut().enumerate() {
                let hg = mean(&hold, &|c| groups(o, c)[k]);
                let per_op: f64 = ops
                    .iter()
                    .map(|s| s.iter().map(|&c| groups(o, c)[k] - hg).sum::<f64>())
                    .sum();
                *x = per_op / ops.len() as f64;
            }
            g
        };
        let mut node = [[0.0; 2]; BITS];
        for (k, n) in node.iter_mut().enumerate() {
            if let Some(u) = o.unit(&stage(k, READ_STAGE)) {
                let worst =
                    |cs: &[usize]| cs.iter().map(|&c| u.by_cycle[c - 1][0]).fold(0.0, f64::max);
                *n = [worst(&READS), worst(&hold)];
            }
        }
        Ops {
            hold_bit: h / BITS as f64,
            write: [above(&writes[0]), above(&writes[1])],
            read: [above(&reads[0]), above(&reads[1])],
            write_groups: split(&writes),
            read_groups: split(&reads),
            node,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_schedule_and_rules() {
        let t = Timing::new(0.6, 100e-9);
        let c = chain(&t);
        c.check().unwrap();
        assert_eq!(c.waves(), CYCLES);
        // every bit holds both values over the run and is read as each
        for k in 0..BITS {
            let r: Vec<bool> = READS.iter().map(|&r| held(k, r as isize)).collect();
            assert_eq!(r, [WRITES[0].1[k], WRITES[1].1[k]]);
            assert_eq!(held(k, -1), !WRITES[0].1[k]);
        }
        let (hold, writes, reads) = spans();
        assert_eq!(hold, [1, 2, 5, 7, 10, 12, 13]);
        assert_eq!((writes[1].clone(), reads[0].clone()), (vec![8, 9], vec![6]));
        // the write controls switch while both sides of each port rest:
        // `in` (level −1) rests in tick 6, `out` (level 8) in tick 7
        let get = |n: &str| c.get(n).unwrap();
        for (port, ctl) in [("r1in_", "wa"), ("r1out_", "wb")] {
            let w = &c.extras.iter().find(|e| e.0 == ctl).unwrap().1;
            let Wave::Windows { windows, .. } = w else {
                panic!()
            };
            for &(on, off) in windows {
                for x in [on, on + 0.5 * t.ramp, off, off + 0.99 * t.ramp] {
                    for l in 0..2 {
                        assert!(
                            c.level_at(&t, get(port), l, x).abs() < 1e-12,
                            "{port} at {x:e}"
                        );
                    }
                }
            }
        }
        // the read port's forward clock pulses on φ1 in read cycles only
        let rd = &c.extras.iter().find(|e| e.0 == READ_CLOCKS[0]).unwrap().1;
        let peak = |cy: usize| cy as f64 * t.cycle() + t.peak(READ_PH);
        assert!((rd.at(&t, peak(6)) - 0.6).abs() < 1e-12 && rd.at(&t, peak(5)).abs() < 1e-12);
    }

    #[test]
    fn ops_subtract_the_hold_energy() {
        use crate::lal2_chain_run::{CycleEnergy, Unit};
        let cyc = |x: f64| CycleEnergy {
            supply: x,
            ..CycleEnergy::default()
        };
        let mut by_cycle = vec![cyc(4.0); CYCLES - 1];
        by_cycle[2] = cyc(6.0); // cycle 3, in write 0's span
        by_cycle[5] = cyc(5.0); // cycle 6, read 0
        let mut track = vec![[0.01, 0.0]; CYCLES - 1];
        track[5][0] = 0.02; // bit 0's read node in read 0
        let unit = Unit {
            by_cycle: track,
            ..Unit::default()
        };
        let o = Outcome {
            cycles: CYCLES - 1,
            clocks: Default::default(),
            clamps: Default::default(),
            gated: Default::default(),
            supply: Default::default(),
            extra: Default::default(),
            loads: 0.0,
            start: 0.0,
            points: 0,
            units: vec![(stage(0, READ_STAGE), unit)],
            by_cycle,
        };
        let x = Ops::of(&o);
        assert_eq!((x.hold_bit, x.write, x.read), (1.0, [2.0, 0.0], [1.0, 0.0]));
        assert_eq!((x.write_groups[4], x.read_groups[4]), (1.0, 0.5));
        assert_eq!(x.node[0], [0.02, 0.01]);
    }
}

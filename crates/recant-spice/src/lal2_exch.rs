//! One bit column of the gate-coupled EXCH-RAM (issue #730, #2 §6, the MEM
//! stage of `recant-core-model::mem`): `N` rows of #274 retention rings on
//! one shared **read** bit line and one shared **write/swap** bit line
//! pair, each a real #17 metal wire `N` row pitches long, as a
//! [`crate::lal2_chain`]. The runs are [`crate::lal2_exch_run`]; the
//! report [`crate::lal2_exch_report`].
//!
//! - **Rows.** Row `k` is a real #274 ring (8 buffer stages `r<k>s<j>`
//!   and its link ports `r<k>in`, `r<k>out`, as [`crate::lal2_rf`]) for
//!   `k < real`; the other rows keep every device on the bit lines (their
//!   read arm and both write switches) but read ideal ring nodes (the 0
//!   or 1 they hold, `u<v>s0/s2/s7`), as [`crate::lal2_rf_column`] does
//!   for its unselected rows. Rows `0..`[`ACTIVE`] are accessed; the
//!   others are never selected (the disturb victims).
//! - **Read.** The read bit line `rbl` is #419's one-hot select stage
//!   ([`crate::lal2_select`], level 1) with one arm per row, `sel_k ∧ S_0`
//!   forward and `sel″_k ∧ S_2` reverse (gate coupling: no ring node has
//!   a conductive path to the line), the rest hold, and one sense stage on
//!   `φ2` at its far end.
//! - **Write.** No per-row driver: the new value comes down the shared
//!   line `wbi` (level −1, the timing of `S_7`) and the old value, which
//!   the read gave, down `wbo` (level 8, the timing of the next `S_0`).
//!   Each is a real 2LAL one-arm select stage at the column's end
//!   ([`driver_inputs`]), reading the periphery's data (ideal sources at
//!   its input) in the waves it writes and holding the line at 0 between. Row `k`'s ports join
//!   the line through real T-gates on its own write selects
//!   `wa<k>`/`wb<k>` (in the ticks where both sides rest,
//!   [`ring::SWITCH_TICKS`]), else their own ring; every other row's
//!   switches stay off ([`OFF`]) with their ports on their own rings.
//! - **Wires.** Every ring and port stage takes the #17 stage wire
//!   ([`crate::lal2_chain_jobs::wiring`]); the three bit lines take
//!   [`bitline`] instead ([`edit`]): `N` row pitches of [`BITLINE_LAYER`],
//!   the pitch the #17 rail rule's (a row's [`ROW_TRANSISTORS`] by
//!   [`cell_width_um`], times the quantile's width factor). Every arm and
//!   the column drivers sit at the near end; the sense stage and every
//!   row's write switches at the far end: the selected row always sees the
//!   whole line.
//!
//! **The schedule** ([`EXCHS`], [`MXORS`]): an EXCH of row `k` reads it
//! in cycle `r` (decode and read: `sel_k` in wave `r`) and swaps in wave
//! `r + 1` (uncompute and write in one link swap, #274), so it spans
//! cycles `r` and `r + 1`; the four EXCHes flip `0 → 1` and `1 → 0` and
//! hold `0 → 0` and `1 → 1`. An MXOR reads only (cycle `r`). The hold
//! reference is every cycle no access touches ([`spans`]).
//!
//! Selects, write selects and the periphery's data are ideal sources (the
//! decoder is #419's deck, priced apart in the report).
//!
//! # Measured (MSIGaming, 2026-11-23, TT 25 °C, ASAP7 SRAM BSIM-CMG)
//!
//! Every column runs 31 real rings (all of the 31-row one; the taller
//! ones keep every row's arm and switches on the lines). `used` is the
//! worst unit's fraction of #20's tolerances (over 1: not functional).
//!
//! | rows | 10 MHz 0.70 V median / p90 | 1 MHz 0.60 V median / p90 |
//! |---|---|---|
//! | 31 | fails 3.48 / 3.77 | fails 1.49 / 1.65 |
//! | 64 | fails 8.75 / 11.14 | fails 2.26 / 2.49 |
//! | 155 | fails 20.59 / 22.64 | fails 3.92 / 4.23 |
//! | 31, 4-fin drivers | fails 1.71 (median) | **holds 0.69** (median) |
//! | 64, 4-fin drivers | — | fails 1.16 (median) |
//!
//! - **Where it breaks: the bit lines' RC.** With minimum drivers no
//!   point holds: the two T-gates in series of a one-fin arm cannot slew
//!   `N` row pitches of M2 within the ramp, so each line (and the ring
//!   ports joined to it) lags its expected pulse by 85–99 mV at 31 rows
//!   and 1 MHz (130–149 mV at 64 rows, 231–264 mV at 31 rows and 10 MHz,
//!   366–422 mV at 64 rows and 10 MHz, 220–254 mV at 155 rows and 1 MHz,
//!   545–596 mV at 155 rows and 10 MHz). The read line is always the worst
//!   (89.5 mV at 31 rows, 1 MHz, median). At 64 rows and 10 MHz the lag
//!   reaches the accessed rings: their port inputs sit 184–234 mV off a
//!   rail while their clocks ramp (the adiabatic rule; 300–343 mV at 155
//!   rows and 10 MHz). Four fins on the
//!   three line-driving stages bring the 31-row line to 34–41 mV at 1 MHz
//!   (functional), but not the 31-row line at 10 MHz (100–120 mV) nor the
//!   64-row line at 1 MHz (61–70 mV).
//! - **Retention and disturb hold everywhere**: the accessed rings take
//!   their new bits and keep them (their stages within tolerance at every
//!   1 MHz point), and the never-selected rings stay within 2.2–11.4 mV
//!   of their stored bits at every point, failing or not: no write
//!   disturb or charge sharing through the off switches.
//! - **Energy per bit above hold**, own / delivered (31 rows, 1 MHz,
//!   median; 4-fin, the one functional point): EXCH 3.76 / 38.8 fJ
//!   (6.72 / 32.4 fJ with minimum drivers), MXOR 2.37 / 19.0 fJ; the idle
//!   column 1.11 / 9.56 fJ per cycle; a held bit 0.114 / 3.76 fJ per
//!   cycle, 0.149 / 4.07 fJ with its share of the idle column. The four
//!   EXCH cases cost the same within 1.5% (0→1, 1→0, 0→0, 1→1): the line
//!   charge, not the data, sets the price. EXCH grows faster than `N`:
//!   own 6.72 → 24.8 fJ (31 → 64 rows, 1 MHz, minimum drivers).
//! - **A 32-bit word's EXCH** (32 columns and `dec5_31` over 2 cycles):
//!   0.183–0.248 pJ over η 0.9768–0.9884 and r 3.457–3.731 at the
//!   functional point (0.0036–0.0144 of the `[I]` memory class, 17.3–50.6
//!   pJ), and 0.206–0.212 pJ in this #730 snapshot at `stage2-10MHz`'s
//!   then-current η 0.9837 (#743 moved `stage2-10MHz` to `ETAS[1]` =
//!   0.9836 and `R_CT[0]` = 3.450). Replacing only the per-access `[I]`
//!   memory class with that η 0.9837 word price (using each workload's Baseline A `E_CMOS`, 15.98
//!   pJ for `sha256` and 19.13 pJ for `crc32`, for the memory term only;
//!   the data classes keep `stage2-10MHz`'s E_cell and D over its own
//!   E_CMOS range, 15.14..39.20 pJ — **UNCALIBRATED, gate open**: no
//!   10 MHz EXCH-RAM point worked in #730, so this mixes picks (#736 runs
//!   the same-clock study, [`crate::lal2_exch_10mhz`]), and **standing
//!   EXCH-RAM hold energy is not charged**) moves `M` on
//!   `sha256::compress` (post-#731 15,192 memory steps) from 0.81–0.99 to
//!   8.3–30.4 and on `crc32::checksum` (19,278 memory steps) from
//!   0.11–0.13 to 0.83–1.21 (its `[I]` control class, 0.69–0.77 of
//!   E_CMOS, then dominates). Charging the measured hold cost (0.149 /
//!   4.07 fJ per bit-cycle, 0.38–0.40 fJ at η 0.9837 over r 3.457–3.731)
//!   over a live EXCH-RAM footprint reduces `M` substantially unless idle
//!   banks are stopped.

use crate::clocks::Timing;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal, Wave};
use crate::lal2_ring as ring;
use crate::lal2_wire::{Mapping, Quantile, RAIL_LAYER, cell_width_um};
use crate::lal2_wire_deck::near;
use crate::wire::{PI_SECTIONS, Rc, Wire};

/// Rows accessed (the rest are never selected).
pub const ACTIVE: usize = 4;

/// The accessed rows' values before the run.
pub const INIT: [bool; ACTIVE] = [false, true, false, true];

/// The EXCHes: `(read cycle, row, new value)`; the swap is in the next
/// wave. The old values are [`INIT`]: `0 → 1`, `1 → 0`, `0 → 0`, `1 → 1`.
pub const EXCHS: [(usize, usize, bool); 4] =
    [(3, 0, true), (5, 1, false), (8, 2, false), (10, 3, true)];

/// The MXORs: `(read cycle, row)`, after every EXCH (each reads the new
/// value).
pub const MXORS: [(usize, usize); 4] = [(13, 0), (14, 1), (16, 2), (17, 3)];

/// Cycles of a run.
pub const CYCLES: usize = 20;

/// The column heights run: 31 (one context's registers), 64 (a small
/// EXCH-RAM sub-array), 155 ([`crate::lal2_rf_column::ARMS`], the stress
/// case).
pub const SIZES: [usize; 3] = [31, 64, 155];

/// Transistors of one row: a #274 ring (8 stages of 24, 16 in its link
/// T-gates) and its read arm (9 per wire).
pub const ROW_TRANSISTORS: usize = 8 * 24 + 16 + 2 * 9;

/// The bit lines' layer (the #17 rail layer, minimum width).
pub const BITLINE_LAYER: &str = RAIL_LAYER;

/// The read bit line.
pub const READ_LINE: &str = "rbl_";

/// The write bit lines: the new value's and the old value's.
pub const WRITE_LINES: [&str; 2] = ["wbi_", "wbo_"];

/// The write select of every row never written (constant 0).
pub const OFF: &str = "woff";

/// The read line's phase.
pub const READ_PH: usize = 1;

/// A column: its rows and how many of them are real rings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    /// Rows on the bit lines.
    pub rows: usize,
    /// Rows `0..real` are real rings.
    pub real: usize,
    /// Fins of every device of the three line-driving stages (the read
    /// line's arms, rest hold and clamps; each write line's driver): 1, the
    /// minimum of every other stage, or more ([`edit`]).
    pub drive: usize,
}

impl Column {
    /// A column of `rows`, the first `real` of them real rings.
    pub fn new(rows: usize, real: usize) -> Result<Column, String> {
        if real < ACTIVE || real > rows {
            return Err(format!("{real} real rows of {rows} (at least {ACTIVE})"));
        }
        Ok(Column {
            rows,
            real,
            drive: 1,
        })
    }

    /// The column with its line-driving stages at `fins` fins.
    pub fn driven_by(self, fins: usize) -> Column {
        Column {
            drive: fins.max(1),
            ..self
        }
    }
}

/// The value row `k` holds in wave `c`.
pub fn held(k: usize, c: isize) -> bool {
    if k >= ACTIVE {
        return k % 2 == 1;
    }
    let mut v = INIT[k];
    for (r, row, new) in EXCHS {
        if row == k && (r + 1) as isize <= c {
            v = new;
        }
    }
    v
}

/// The row read in wave `c` (an EXCH's or an MXOR's read).
pub fn read_in(c: isize) -> Option<usize> {
    let e = EXCHS.iter().map(|x| (x.0, x.1));
    e.chain(MXORS).find(|x| x.0 as isize == c).map(|x| x.1)
}

/// The row written in wave `c` and its new value.
pub fn write_in(c: isize) -> Option<(usize, bool)> {
    EXCHS
        .iter()
        .find(|x| (x.0 + 1) as isize == c)
        .map(|x| (x.1, x.2))
}

/// The cycles of the run by what they hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Spans {
    /// Cycles no access touches (from 1).
    pub hold: Vec<usize>,
    /// Each EXCH's cycles.
    pub exch: Vec<[usize; 2]>,
    /// Each MXOR's cycle.
    pub mxor: Vec<usize>,
}

/// The [`Spans`] of the schedule.
pub fn spans() -> Spans {
    let exch: Vec<[usize; 2]> = EXCHS.iter().map(|x| [x.0, x.0 + 1]).collect();
    let mxor: Vec<usize> = MXORS.iter().map(|x| x.0).collect();
    let busy: Vec<usize> = exch.iter().flatten().chain(&mxor).copied().collect();
    let hold = (1..CYCLES).filter(|c| !busy.contains(c)).collect();
    Spans { hold, exch, mxor }
}

/// Row `k`'s read select and its copy (an unselected row's: [`OFF`]'s).
pub fn select(k: usize) -> [String; 2] {
    if k < ACTIVE {
        [format!("sl{k}_"), format!("sl{k}c_")]
    } else {
        ["off_".into(), "offc_".into()]
    }
}

/// Row `k`'s write selects (`in`, `out`).
pub fn write_select(k: usize) -> [String; 2] {
    if k < ACTIVE {
        [format!("wa{k}"), format!("wb{k}")]
    } else {
        [OFF.into(), OFF.into()]
    }
}

/// Row `k`'s link ports (`in`, `out`).
pub fn ports(k: usize) -> [String; 2] {
    [format!("r{k}in_"), format!("r{k}out_")]
}

/// A write line's driver inputs at its forward level (`<x>c` their copies
/// at its reverse level): its enable (the column writes in this wave),
/// its data (the periphery's, a value in every wave) and its rest hold
/// (the enable's complement). A 2LAL stage whose input has no value
/// (both wires at 0) passes its clock on both outputs, so the line's
/// driver is a one-arm select ([`crate::lal2_select`]), which holds the
/// line at 0 between writes.
pub fn driver_inputs(line: &str) -> [String; 3] {
    let p = line.trim_end_matches('_');
    [format!("{p}e_"), format!("{p}d_"), format!("{p}r_")]
}

/// The ideal ring node of value `v` at stage `j` (0, 2 or 7).
fn ideal(v: bool, j: usize) -> String {
    format!("u{}s{j}_", u8::from(v))
}

/// Row `k`'s ring nodes `S_0`, `S_2`, `S_7` in `col`.
pub fn ring_nodes(col: &Column, k: usize) -> [String; 3] {
    [0, 2, ring::STAGES - 1].map(|j| {
        if k < col.real {
            ring::signal(k, j)
        } else {
            ideal(held(k, 0), j)
        }
    })
}

/// The column over [`CYCLES`] cycles at `t` (the write windows need its
/// tick).
pub fn chain(col: &Column, t: &Timing) -> Chain {
    let waves: Vec<isize> = (-1..=CYCLES as isize).collect();
    let at = |f: &dyn Fn(isize) -> Option<bool>| waves.iter().map(|&c| f(c)).collect::<Vec<_>>();
    let mut signals = Vec::new();
    let mut driven = |name: String, level: isize, values: Vec<Option<bool>>| {
        signals.push(Signal {
            name,
            level,
            kind: Kind::Driven,
            values,
        });
    };
    for k in 0..ACTIVE {
        let [s, sc] = select(k);
        let v = at(&|c| Some(read_in(c) == Some(k)));
        driven(s, 0, v.clone());
        driven(sc, 2, v);
    }
    for (s, lv) in [("", 0), ("c", 2)] {
        driven(format!("off{s}_"), lv, at(&|_| Some(false)));
        driven(format!("rest{s}_"), lv, at(&|c| Some(read_in(c).is_none())));
    }
    if col.real < col.rows {
        for v in [false, true] {
            for (j, lv) in [(0, 0), (2, 2), (ring::STAGES - 1, 7)] {
                driven(ideal(v, j), lv, at(&|_| Some(v)));
            }
        }
    }
    let new = at(&|c| write_in(c).map(|x| x.1));
    let old = at(&|c| write_in(c + 1).map(|x| held(x.0, c)));
    let lines = [(WRITE_LINES[0], -1, &new), (WRITE_LINES[1], 8, &old)];
    for (line, level, v) in lines {
        let [e, d, r] = driver_inputs(line);
        for (sfx, lv) in [("", level - 1), ("c", level + 1)] {
            let on: Vec<Option<bool>> = v.iter().map(|x| Some(x.is_some())).collect();
            let off = on.iter().map(|x| x.map(|y| !y)).collect();
            driven(format!("{e}{sfx}"), lv, on);
            driven(
                format!("{d}{sfx}"),
                lv,
                v.iter().map(|x| x.or(Some(false))).collect(),
            );
            driven(format!("{r}{sfx}"), lv, off);
        }
    }
    let stage =
        |name: &str, level: isize, op: Op, fwd: Vec<String>, rev: Vec<String>, values| Signal {
            name: name.into(),
            level,
            kind: Kind::Stage {
                op,
                fwd,
                rev,
                gated: None,
            },
            values,
        };
    for (line, level, v) in lines {
        let ins = driver_inputs(line);
        let fwd = ins.to_vec();
        let rev = ins.map(|x| format!("{x}c")).to_vec();
        signals.push(stage(line, level, Op::Select(1), fwd, rev, v.clone()));
    }
    let [wbi, wbo] = WRITE_LINES;
    let n = ring::STAGES;
    for k in 0..col.rows {
        let h = at(&|c| Some(held(k, c)));
        let [inp, out] = ports(k);
        let [s0, _, s7] = ring_nodes(col, k);
        let [wa, wb] = write_select(k);
        let link = |name: &str, level: isize, ring: &str, driver: &str, ctl: &str| Signal {
            name: name.into(),
            level,
            kind: Kind::Link {
                ring: ring.into(),
                driver: driver.into(),
                ctl: ctl.into(),
            },
            values: h.clone(),
        };
        signals.push(link(&inp, -1, &s7, wbi, &wa));
        signals.push(link(&out, n as isize, &s0, wbo, &wb));
        if k >= col.real {
            continue;
        }
        for j in 0..n {
            let [(f, _), (r, _)] = ring::feeds(n, j);
            let base = |x: ring::Feed| match x {
                ring::Feed::Stage(i) => ring::signal(k, i),
                ring::Feed::In => inp.clone(),
                ring::Feed::Out => out.clone(),
            };
            let name = ring::signal(k, j);
            signals.push(stage(
                &name,
                j as isize,
                Op::Buf,
                vec![base(f)],
                vec![base(r)],
                h.clone(),
            ));
        }
    }
    let (mut fwd, mut rev) = (Vec::new(), Vec::new());
    for k in 0..col.rows {
        let ([s, sc], [s0, s2, _]) = (select(k), ring_nodes(col, k));
        fwd.extend([s, s0]);
        rev.extend([sc, s2]);
    }
    fwd.push("rest_".into());
    rev.push("restc_".into());
    let values = at(&|c| read_in(c).map(|k| held(k, c)));
    let read = stage(
        READ_LINE,
        READ_PH as isize,
        Op::Select(col.rows),
        fwd,
        rev,
        values,
    );
    signals.push(read);
    Chain {
        signals,
        loads: vec![Load {
            from: READ_LINE.into(),
            ph: READ_PH + 1,
        }],
        extras: extras(t),
        cycles: CYCLES,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// The write selects' sources: each accessed row's (high from its switch
/// tick of the wave before its swap to that of the swap, #20's windows)
/// and [`OFF`], each with its complement (shared with the bank of
/// [`crate::lal2_exch_hier`]).
pub fn extras(t: &Timing) -> Vec<(String, Wave)> {
    let mut v = Vec::new();
    let mut both = |name: String, windows: Vec<(f64, f64)>| {
        for invert in [false, true] {
            let n = if invert {
                format!("{name}b")
            } else {
                name.clone()
            };
            let windows = windows.clone();
            v.push((n, Wave::Windows { windows, invert }));
        }
    };
    for k in 0..ACTIVE {
        for (ctl, tick) in write_select(k).into_iter().zip(ring::SWITCH_TICKS) {
            let edge = |c: usize| c as f64 * t.cycle() + tick as f64 * t.tick();
            let w = EXCHS.iter().filter(|x| x.1 == k);
            both(ctl, w.map(|x| (edge(x.0), edge(x.0 + 1))).collect());
        }
    }
    both(OFF.into(), Vec::new());
    v
}

/// `chain` with every link's shared driver replaced by a per-row view of
/// it (the line's value in the waves where that row's switch is on, else
/// none), so that [`Chain::check`] checks each row's link against its own
/// writes.
pub fn view(chain: &Chain) -> Chain {
    let mut c = chain.clone();
    let mut extra = Vec::new();
    for s in &mut c.signals {
        let Kind::Link { driver, .. } = &mut s.kind else {
            continue;
        };
        let k: usize = s.name[1..]
            .split(|x: char| !x.is_ascii_digit())
            .next()
            .and_then(|x| x.parse().ok())
            .expect("a row port");
        let is_in = *driver == WRITE_LINES[0];
        let line = chain.get(driver).expect("the shared line");
        let values = (0..line.values.len())
            .map(|w| {
                let c = w as isize - 1;
                let mine = if is_in { write_in(c) } else { write_in(c + 1) };
                mine.filter(|x| x.0 == k).and(line.values[w])
            })
            .collect();
        let name = format!("{}v_", s.name);
        *driver = name.clone();
        extra.push(Signal {
            name,
            level: s.level,
            kind: Kind::Driven,
            values,
        });
    }
    c.signals.extend(extra);
    c
}

/// One row's pitch along the bit lines with quantile `q`, µm.
pub fn pitch_um(q: Quantile) -> f64 {
    cell_width_um(ROW_TRANSISTORS) * Mapping::factor(q)
}

/// A bit line of `rows` rows with quantile `q`.
pub fn bitline(rows: usize, q: Quantile) -> Result<Wire, String> {
    let rc = Rc::asap7();
    Ok(Wire::on(
        rc.layer(BITLINE_LAYER)?,
        rows as f64 * pitch_um(q),
    ))
}

/// The bit lines' wires (both symbols of each line).
pub fn bitline_wires() -> Vec<String> {
    let lines = [READ_LINE, WRITE_LINES[0], WRITE_LINES[1]];
    lines
        .iter()
        .flat_map(|x| (0..2u8).map(move |l| crate::lal2_chain::wire(x, l)))
        .collect()
}

/// Whether device node `n` belongs to a line-driving stage: its gates'
/// outputs and their inner nodes, its near-end output or its rail taps
/// (never the far end, where the rows' switches and the sense stage sit).
pub fn driver_node(n: &str) -> bool {
    let lines = [READ_LINE, WRITE_LINES[0], WRITE_LINES[1]];
    lines.iter().any(|u| {
        n.starts_with(&format!("{u}f"))
            || n.starts_with(&format!("{u}v"))
            || (0..2).any(|l| n == format!("{u}{l}h_n"))
            || n.ends_with(&format!("_{u}"))
            || n.contains(&format!("_{u}_m"))
    })
}

/// The deck `body` of `col` with every bit line's stage wire replaced by
/// [`bitline`] (the same nodes, so the nodeset holds), and the
/// line-driving stages' devices at [`Column::drive`] fins.
pub fn edit(body: &str, col: &Column, q: Quantile) -> Result<String, String> {
    let rows = col.rows;
    let wires = bitline_wires();
    let ours = |l: &str| {
        wires
            .iter()
            .any(|x| l.starts_with(&format!("Rw{x}_")) || l.starts_with(&format!("Cw{x}_")))
    };
    let mut out = String::new();
    let (mut dropped, mut sized) = (0, 0);
    for l in body.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let device = l.starts_with('N') && l.ends_with(" nfin=1") && f.len() > 5;
        if ours(l) {
            dropped += 1;
        } else if col.drive > 1 && device && f[1..5].iter().any(|n| driver_node(n)) {
            sized += 1;
            out += &l.replace(" nfin=1", &format!(" nfin={}", col.drive));
            out.push('\n');
        } else {
            out += l;
            out.push('\n');
        }
    }
    if col.drive > 1 && sized == 0 {
        return Err("no line-driving device to size".into());
    }
    let want = wires.len() * (2 * PI_SECTIONS + 1);
    if dropped != want {
        return Err(format!("{dropped} bit line wire elements, not {want}"));
    }
    let w = bitline(rows, q)?;
    for x in &wires {
        out += &w.pi(x, &near(x), x).0;
    }
    Ok(out)
}

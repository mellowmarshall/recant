//! A 2-level hierarchical slice of the gate-coupled EXCH-RAM bank (issue
//! #740, after #730's flat column [`crate::lal2_exch`] and #736's 10 MHz
//! sub-columns [`crate::lal2_exch_10mhz`]): one bit of `S` local
//! sub-columns of `N` rows each (`S·N` words), joined through real 2LAL
//! sub-column select stages to global read and write bit lines that span
//! all `S` sub-columns. The runs are [`crate::lal2_exch_hier_run`]; the
//! report is [`crate::lal2_exch_hier_report`].
//!
//! - **Rows.** Sub-column `s` holds rows `s·N … s·N + N − 1`. Every row of
//!   the first [`Bank::real_subs`] sub-columns is a real #274 ring. The
//!   rows of the other sub-columns keep every device on their local lines
//!   (their read arms and write switches), but they read ideal ring nodes,
//!   as #730's ideal rows do. Rows `0..`[`x::ACTIVE`] (in sub-column 0)
//!   are accessed with #730's schedule ([`x::EXCHS`], [`x::MXORS`]). The
//!   other rows of sub-column 0 are the local victims. Sub-column 1 is an
//!   unselected sub-column of real rings: the remote victims.
//! - **Local read.** Each sub-column has #730's local read line `rbl<s>`
//!   (level 1: `sel_k ∧ S_0` forward, `sel′_k ∧ S_2` reverse, and its rest
//!   hold). The global read stage needs a Bennett copy of that line at
//!   level 3, so each sub-column also has a second local line `rbr<s>`
//!   (level 3: `sel′_k ∧ S_2` forward, `sel″_k ∧ S_4` reverse). The
//!   uncompute of a 2-level read takes this second local line.
//! - **Global read.** `grbl` (level 2) is a one-hot select stage of `S`
//!   arms, `g_s ∧ rbl<s>` forward and `g′_s ∧ rbr<s>` reverse, with its
//!   rest hold. The sense stage reads it on `φ3` at its far end. Every
//!   unselected sub-column's arm is a real arm on the global line.
//! - **Write.** A 2LAL one-arm driver at the bank's end drives each global
//!   write line: `gwbi` (level −2, the new value) and `gwbo` (level 7, the
//!   old value), and their Bennett copies `gwbic` (level 0) and `gwboc`
//!   (level 9). The periphery's data are ideal sources at the drivers'
//!   inputs. Each sub-column has its own local write stages `wbi<s>`
//!   (level −1) and `wbo<s>` (level 8): a one-arm select of the global line
//!   (forward) and of its copy (reverse), enabled by that sub-column's
//!   write enable. The rows' write switches join these local lines as in
//!   #730 ([`x::extras`]). An unselected sub-column's local write stages
//!   rest at 0, and their inputs stay on the global lines.
//! - **Wires.** Every local line is `N` row pitches of the #17 rail layer
//!   ([`x::bitline`]). Every global line is `S·N` row pitches (row cells
//!   only: each sub-column's local line stages add ~360 transistors
//!   beside 8 × 226 row devices, ~20% extra pitch not included here). The
//!   drivers sit at the near end; the readers sit at the far end, so the
//!   selected sub-column sees the whole global line and the selected row
//!   sees the whole local line. [`Bank::local`] sizes the local
//!   line-driving stages and [`Bank::global`] sizes the global ones
//!   ([`edit`]).
//!
//! Row selects, sub-column selects, write enables, write switches and the
//! periphery's data are ideal sources. The report prices the decoders.
//!
//! # Measured (MSIGaming, 2026-11-23, 10 MHz SRAM 0.70 V, TT 25 °C, ASAP7 BSIM-CMG)
//!
//! Every slice has `N` = 8 rows per sub-column with #736's 4-fin local
//! drivers, sub-columns 0 and 1 all real rings (16 rings). #20's
//! tolerances are unchanged. `used`: the worst unit's fraction of the
//! tolerances; `grbl`: the global read line's worst lag in the read
//! cycles; word EXCH in this #740 snapshot at η 0.9837 over r 3.457–3.731
//! (**UNCALIBRATED**; #743 moved `stage2-10MHz` to `ETAS[1]` = 0.9836 and
//! `R_CT[0]` = 3.450).
//!
//! | point (global fins / layer) | words | used | grbl, mV | verdict | word EXCH, pJ |
//! |---|---|---|---|---|---|
//! | S4 median, 4 / M2 | 32 | 1.47 | 103.0 | fails | — |
//! | S8 median, 4 / M2 | 64 | 2.77 | 193.5 | fails | — |
//! | S16 median, 4 / M2 | 128 | 9.29 | 383.2 | fails | — |
//! | S4 median, 8 / M6 | 32 | 0.92 | 64.1 | **holds** | 0.638–0.654 |
//! | S4 p90, 8 / M6 | 32 | 1.05 | 73.5 | fails | — |
//! | S8 median, 8 / M6 | 64 | 1.70 | 118.9 | fails | — |
//! | S8 median, 16 / M6 | 64 | 1.23 | 85.8 | fails | — |
//! | S4 median, 8 / M8 | 32 | 0.52 | 36.5 | **holds** | **0.322–0.334** |
//! | S4 p90, 8 / M8 | 32 | 0.61 | 43.0 | **holds** | 0.380–0.393 |
//! | S8 median, 8 / M8 | 64 | 1.09 | 76.0 | fails | — |
//! | S8 median, 16 / M8 | 64 | 0.71 | 49.7 | **holds** | 0.653–0.672 |
//! | S8 p90, 16 / M8 | 64 | 0.84 | 58.9 | **holds** | 0.827–0.849 |
//! | S16 median, 16 / M8 | 128 | 1.59 | 111.0 | fails | — |
//!
//! - **The 10 MHz envelope.** On #730's minimum-width M2 rule no global line
//!   holds, not even across 4 sub-columns. On M8 (0.28× M2's resistance
//!   and 0.59× its capacitance per µm) 4 sub-columns hold with 8-fin global
//!   drivers and 8 sub-columns with 16-fin drivers, both wires. On M6, only
//!   4 sub-columns on the median wire hold. No 16-sub-column (128-word)
//!   slice holds: M8 with 16 fins still lags 111 mV. Every failure is a
//!   global line's RC: all five global lines lag together (the read line
//!   worst). At S16 on M2 the global write lines' lag also puts every
//!   sub-column's local write stage 195 mV off a rail while its clock
//!   ramps.
//! - **Retention and zero disturb everywhere.** At every point, failing or
//!   not, the accessed rings track within 27.8–43.1 mV and take all four
//!   EXCH cases (`0→1, 1→0, 0→0, 1→1`) and the MXORs. The local victims and
//!   the remote victims (sub-column 1's real rings, on the global lines
//!   through their unselected local stages) stay within 8.2–12.9 mV. Every
//!   unselected sub-column's local lines stay within 0.8 mV of 0.
//! - **Energy** (per bit, own / delivered, median, aJ): mean EXCH 5553 /
//!   75152 at S4 M8, 12583 / 133552 at S8 M8 16-fin (3-cycle hold
//!   reference; #736's single sub-column is 1046 / 15533 on #730's 7-cycle
//!   reference, ~1.5% above the 3-cycle reference). Held bit with bank
//!   share: 104 / 6597 (S4), 99 / 6588 (S8). The global lines' clock
//!   delivery dominates.
//! - **Full-hierarchy word EXCH** (32 slices, the 3→8 local decoder with
//!   its level-4 copies, the 3→8 upper decoder, 2 cycles): **0.322–0.334
//!   pJ** at S4 M8 median (0.380–0.393 p90), 0.653–0.672 at S8 M8 16-fin
//!   (0.827–0.849 p90). #736's single sub-column with the same accounting
//!   is 0.065–0.068 pJ median (0.079–0.081 p90), so the hierarchy adds
//!   **4.9×** (32 words) and **9.9×** (64 words). **Ideal boundary:** the
//!   decoded lines' drive across a word's 32 slices (row and sub-column
//!   selects, write enables), the write switches' controls and the
//!   periphery's data are ideal; global wire length uses `S·N` row pitches
//!   only and omits each sub-column's local periphery (~20% extra length,
//!   which could push near-limit points such as S4 M6 median at 0.92 and
//!   S8 M8 16-fin p90 at 0.84 over tolerance); the bank's η is #18's
//!   (uncalibrated).

use crate::clocks::Timing;
use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};
use crate::lal2_exch::{self as x, ACTIVE, CYCLES, held, read_in, write_in};
use crate::lal2_ring as ring;
use crate::lal2_wire::Quantile;
use crate::lal2_wire_deck::near;
use crate::wire::PI_SECTIONS;

/// The sub-column counts studied: 4, 8 and 16.
pub const SUBS: [usize; 3] = [4, 8, 16];

/// The global read line.
pub const GLOBAL_READ: &str = "grbl_";

/// The global write lines (new value, old value) and their Bennett copies.
pub const GLOBAL_WRITE: [&str; 4] = ["gwbi_", "gwbic_", "gwbo_", "gwboc_"];

/// The levels of [`GLOBAL_WRITE`].
pub const GLOBAL_LEVELS: [isize; 4] = [-2, 0, 7, 9];

/// The global read line's phase, and the sense stage's phase.
pub const GLOBAL_PH: usize = 2;

/// One bank slice: its sub-columns, their rows, and the drive strengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bank {
    /// Sub-columns on the global lines.
    pub subs: usize,
    /// Rows per sub-column.
    pub rows: usize,
    /// Sub-columns `0..real_subs` hold real rings.
    pub real_subs: usize,
    /// Fins of the local line-driving stages.
    pub local: usize,
    /// Fins of the global line-driving stages.
    pub global: usize,
    /// The global lines' layer (the local lines stay on
    /// [`x::BITLINE_LAYER`]).
    pub layer: &'static str,
}

impl Bank {
    /// A bank of `subs` sub-columns of `rows` rows, sub-columns
    /// `0..real_subs` real, with local and global drivers at `local` and
    /// `global` fins.
    pub fn new(
        subs: usize,
        rows: usize,
        real_subs: usize,
        local: usize,
        global: usize,
    ) -> Result<Bank, String> {
        if subs < 2 || rows <= ACTIVE || real_subs == 0 || real_subs > subs {
            return Err(format!("bank of {subs} × {rows} rows, {real_subs} real"));
        }
        Ok(Bank {
            subs,
            rows,
            real_subs,
            local: local.max(1),
            global: global.max(1),
            layer: x::BITLINE_LAYER,
        })
    }

    /// The bank with its global lines on `layer` (minimum width, the
    /// setRC values).
    pub fn on_layer(self, layer: &'static str) -> Bank {
        Bank { layer, ..self }
    }

    /// Words (rows) of the bank.
    pub fn words(&self) -> usize {
        self.subs * self.rows
    }

    /// Rows `0..real` are real rings.
    pub fn real(&self) -> usize {
        self.real_subs * self.rows
    }

    /// The sub-column of row `k`.
    pub fn sub(&self, k: usize) -> usize {
        k / self.rows
    }

    /// A short label: `S<subs>xN<rows>/<wire>/l<local>g<global>`, and
    /// `/<layer>` for global lines off [`x::BITLINE_LAYER`].
    pub fn label(&self, q: Quantile) -> String {
        format!(
            "S{}xN{}/{}/l{}g{}{}",
            self.subs,
            self.rows,
            q.name(),
            self.local,
            self.global,
            self.layer_tag()
        )
    }

    /// `/<layer>` for global lines off [`x::BITLINE_LAYER`], else empty.
    pub fn layer_tag(&self) -> String {
        if self.layer == x::BITLINE_LAYER {
            String::new()
        } else {
            format!("/{}", self.layer)
        }
    }
}

/// Sub-column `s`'s local lines: read, read copy, write new, write old.
pub fn local_lines(s: usize) -> [String; 4] {
    ["rbl", "rbr", "wbi", "wbo"].map(|p| format!("{p}{s}_"))
}

/// Row `k`'s read select at levels 0, 2 and 4 (an unselected row's: the
/// constant 0's).
pub fn select(k: usize) -> [String; 3] {
    if k < ACTIVE {
        ["", "c", "q"].map(|c| format!("sl{k}{c}_"))
    } else {
        ["off_", "offc_", "offq_"].map(String::from)
    }
}

/// Sub-column `s`'s read rest hold at levels 0, 2 and 4.
pub fn rest(s: usize) -> [String; 3] {
    let p = if s == 0 { "rest0" } else { "idle" };
    ["", "c", "q"].map(|c| format!("{p}{c}_"))
}

/// Sub-column `s`'s global read select at levels 1 and 3.
pub fn global_select(s: usize) -> [String; 2] {
    let p = if s == 0 { "gs0" } else { "gsoff" };
    [format!("{p}_"), format!("{p}c_")]
}

/// Sub-column `s`'s write enable and rest of side `side` (0: new value, 1:
/// old value), forward and reverse: `[e, r, e′, r′]`.
pub fn enables(s: usize, side: usize) -> [String; 4] {
    let p = ["lwi", "lwo"][side];
    let [e, r] = if s == 0 {
        [format!("{p}0e_"), format!("{p}0r_")]
    } else {
        [format!("{p}off_"), format!("{p}on_")]
    };
    [e.clone(), r.clone(), format!("{e}c"), format!("{r}c")]
}

/// The ideal ring node of value `v` at stage `j`.
fn ideal(v: bool, j: usize) -> String {
    format!("u{}s{j}_", u8::from(v))
}

/// The ring stages each read port uses: `S_0`, `S_2`, `S_4`, `S_7`.
pub const READ_STAGES: [usize; 4] = [0, 2, 4, ring::STAGES - 1];

/// Row `k`'s ring nodes of [`READ_STAGES`] in `bank`.
pub fn ring_nodes(bank: &Bank, k: usize) -> [String; 4] {
    READ_STAGES.map(|j| {
        if k < bank.real() {
            ring::signal(k, j)
        } else {
            ideal(held(k, 0), j)
        }
    })
}

/// The bank over [`CYCLES`] cycles at `t`.
pub fn chain(bank: &Bank, t: &Timing) -> Chain {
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
    let lv3 = [0, 2, 4];
    for k in 0..ACTIVE {
        let v = at(&|c| Some(read_in(c) == Some(k)));
        for (s, lv) in select(k).into_iter().zip(lv3) {
            driven(s, lv, v.clone());
        }
    }
    let idle_read = at(&|c| Some(read_in(c).is_none()));
    let busy_read = at(&|c| Some(read_in(c).is_some()));
    for (i, lv) in lv3.into_iter().enumerate() {
        driven(select(ACTIVE)[i].clone(), lv, at(&|_| Some(false)));
        driven(rest(0)[i].clone(), lv, idle_read.clone());
        driven(rest(1)[i].clone(), lv, at(&|_| Some(true)));
    }
    for (i, lv) in [1, 3].into_iter().enumerate() {
        driven(global_select(0)[i].clone(), lv, busy_read.clone());
        driven(global_select(1)[i].clone(), lv, at(&|_| Some(false)));
        driven(["grest_", "grestc_"][i].into(), lv, idle_read.clone());
    }
    if bank.real() < bank.words() {
        for v in [false, true] {
            for j in READ_STAGES {
                driven(ideal(v, j), j as isize, at(&|_| Some(v)));
            }
        }
    }
    let new = at(&|c| write_in(c).map(|w| w.1));
    let old = at(&|c| write_in(c + 1).map(|w| held(w.0, c)));
    let data = [&new, &new, &old, &old];
    for ((line, level), v) in GLOBAL_WRITE.iter().zip(GLOBAL_LEVELS).zip(data) {
        let [e, d, r] = x::driver_inputs(line);
        let on: Vec<Option<bool>> = v.iter().map(|w| Some(w.is_some())).collect();
        let off: Vec<Option<bool>> = on.iter().map(|w| w.map(|y| !y)).collect();
        let d_v: Vec<Option<bool>> = v.iter().map(|w| w.or(Some(false))).collect();
        for (sfx, lv) in [("", level - 1), ("c", level + 1)] {
            driven(format!("{e}{sfx}"), lv, on.clone());
            driven(format!("{d}{sfx}"), lv, d_v.clone());
            driven(format!("{r}{sfx}"), lv, off.clone());
        }
    }
    for (side, (v, level)) in [(&new, -2), (&old, 7)].into_iter().enumerate() {
        let on: Vec<Option<bool>> = v.iter().map(|w| Some(w.is_some())).collect();
        let off: Vec<Option<bool>> = on.iter().map(|w| w.map(|y| !y)).collect();
        for s in [0, 1] {
            let [e, r, ec, rc] = enables(s, side);
            let (e_v, r_v) = if s == 0 {
                (on.clone(), off.clone())
            } else {
                (at(&|_| Some(false)), at(&|_| Some(true)))
            };
            driven(e, level, e_v.clone());
            driven(ec, level + 2, e_v);
            driven(r, level, r_v.clone());
            driven(rc, level + 2, r_v);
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
    for ((line, level), v) in GLOBAL_WRITE.iter().zip(GLOBAL_LEVELS).zip(data) {
        let ins = x::driver_inputs(line);
        let rev = ins.clone().map(|i| format!("{i}c")).to_vec();
        signals.push(stage(
            line,
            level,
            Op::Select(1),
            ins.to_vec(),
            rev,
            v.clone(),
        ));
    }
    let none = at(&|_| None);
    for s in 0..bank.subs {
        let [_, _, wbi, wbo] = local_lines(s);
        let sides = [(&wbi, -1, 0, &new), (&wbo, 8, 2, &old)];
        for (side, (line, level, g, v)) in sides.into_iter().enumerate() {
            let [e, r, ec, rc] = enables(s, side);
            let fwd = vec![e, GLOBAL_WRITE[g].into(), r];
            let rev = vec![ec, GLOBAL_WRITE[g + 1].into(), rc];
            let v = if s == 0 { v.clone() } else { none.clone() };
            signals.push(stage(line, level, Op::Select(1), fwd, rev, v));
        }
    }
    let n = ring::STAGES;
    for k in 0..bank.words() {
        let s = bank.sub(k);
        let [_, _, wbi, wbo] = local_lines(s);
        let h = at(&|c| Some(held(k, c)));
        let [inp, out] = x::ports(k);
        let [s0, _, _, s7] = ring_nodes(bank, k);
        let [wa, wb] = x::write_select(k);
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
        signals.push(link(&inp, -1, &s7, &wbi, &wa));
        signals.push(link(&out, n as isize, &s0, &wbo, &wb));
        if k >= bank.real() {
            continue;
        }
        for j in 0..n {
            let [(f, _), (r, _)] = ring::feeds(n, j);
            let base = |y: ring::Feed| match y {
                ring::Feed::Stage(i) => ring::signal(k, i),
                ring::Feed::In => inp.clone(),
                ring::Feed::Out => out.clone(),
            };
            signals.push(stage(
                &ring::signal(k, j),
                j as isize,
                Op::Buf,
                vec![base(f)],
                vec![base(r)],
                h.clone(),
            ));
        }
    }
    let read = at(&|c| read_in(c).map(|k| held(k, c)));
    for s in 0..bank.subs {
        let [rbl, rbr, _, _] = local_lines(s);
        let [r0, r2, r4] = rest(s);
        let mut arms = [vec![], vec![], vec![]];
        for k in s * bank.rows..(s + 1) * bank.rows {
            let ([a, b, c], [n0, n2, n4, _]) = (select(k), ring_nodes(bank, k));
            arms[0].extend([a, n0]);
            arms[1].extend([b, n2]);
            arms[2].extend([c, n4]);
        }
        let [mut a0, mut a2, mut a4] = arms;
        a0.push(r0);
        a2.push(r2);
        a4.push(r4);
        let v = if s == 0 { read.clone() } else { none.clone() };
        let op = Op::Select(bank.rows);
        signals.push(stage(&rbl, 1, op, a0, a2.clone(), v.clone()));
        signals.push(stage(&rbr, 3, op, a2, a4, v));
    }
    let (mut fwd, mut rev) = (Vec::new(), Vec::new());
    for s in 0..bank.subs {
        let ([g, gc], [rbl, rbr, _, _]) = (global_select(s), local_lines(s));
        fwd.extend([g, rbl]);
        rev.extend([gc, rbr]);
    }
    fwd.push("grest_".into());
    rev.push("grestc_".into());
    let op = Op::Select(bank.subs);
    signals.push(stage(GLOBAL_READ, GLOBAL_PH as isize, op, fwd, rev, read));
    Chain {
        signals,
        loads: vec![Load {
            from: GLOBAL_READ.into(),
            ph: GLOBAL_PH + 1,
        }],
        extras: x::extras(t),
        cycles: CYCLES,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// `chain` with every row link's shared driver replaced by a per-row view
/// of its local line (the line's value in the waves where that row's
/// switch is on, else none), so that [`Chain::check`] checks each row's
/// link against its own writes. The global read's arms of the unselected
/// sub-columns read local lines that never carry a value, and the check
/// takes a stage's value only where every input carries one: those arms
/// read a constant 0 in the view instead (their select is 0 in every wave,
/// so the function is the same).
pub fn view(chain: &Chain) -> Chain {
    let mut c = chain.clone();
    let mut extra: Vec<Signal> = Vec::new();
    for s in &mut c.signals {
        if let Kind::Stage { fwd, rev, .. } = &mut s.kind
            && s.name == GLOBAL_READ
        {
            for i in fwd.iter_mut().chain(rev.iter_mut()) {
                let line = chain.get(i).expect("an input");
                if line.kind == Kind::Driven || line.values.iter().any(Option::is_some) {
                    continue;
                }
                *i = format!("{i}x_");
                extra.push(Signal {
                    name: i.clone(),
                    level: line.level,
                    kind: Kind::Driven,
                    values: vec![Some(false); line.values.len()],
                });
            }
        }
        let Kind::Link { driver, .. } = &mut s.kind else {
            continue;
        };
        let k: usize = s.name[1..]
            .split(|y: char| !y.is_ascii_digit())
            .next()
            .and_then(|y| y.parse().ok())
            .expect("a row port");
        let is_in = s.name.ends_with("in_");
        let line = chain.get(driver).expect("the local line");
        let values = (0..line.values.len())
            .map(|w| {
                let c = w as isize - 1;
                let mine = if is_in { write_in(c) } else { write_in(c + 1) };
                mine.filter(|y| y.0 == k).and(line.values[w])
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

/// Every bit line of `bank`: `(line, rows long, fins, layer)`.
pub fn lines(bank: &Bank) -> Vec<(String, usize, usize, &'static str)> {
    let (g, f, l) = (bank.words(), bank.global, bank.layer);
    let mut v = vec![(GLOBAL_READ.to_string(), g, f, l)];
    v.extend(GLOBAL_WRITE.iter().map(|u| (u.to_string(), g, f, l)));
    for s in 0..bank.subs {
        let b = x::BITLINE_LAYER;
        v.extend(local_lines(s).map(|u| (u, bank.rows, bank.local, b)));
    }
    v
}

/// A line `rows` row pitches long on `layer` with quantile `q`.
pub fn line_wire(rows: usize, layer: &str, q: Quantile) -> Result<crate::wire::Wire, String> {
    let rc = crate::wire::Rc::asap7();
    let len = rows as f64 * x::pitch_um(q);
    Ok(crate::wire::Wire::on(rc.layer(layer)?, len))
}

/// Whether device node `n` belongs to the stage that drives line `u`: its
/// gates' outputs and their inner nodes, its near-end output or its rail
/// taps (never the far end, where the line's readers sit).
pub fn drives(n: &str, u: &str) -> bool {
    n.starts_with(&format!("{u}f"))
        || n.starts_with(&format!("{u}v"))
        || (0..2).any(|l| n == format!("{u}{l}h_n"))
        || n.ends_with(&format!("_{u}"))
        || n.contains(&format!("_{u}_m"))
}

/// The deck `body` of `bank` with every bit line's stage wire replaced by
/// its [`x::bitline`] (the same nodes, so the nodeset holds), and each
/// line-driving stage's devices at its line's fins.
pub fn edit(body: &str, bank: &Bank, q: Quantile) -> Result<String, String> {
    let lines = lines(bank);
    let wires: Vec<(String, usize, &str)> = lines
        .iter()
        .flat_map(|(u, rows, _, ly)| {
            (0..2u8).map(move |l| (crate::lal2_chain::wire(u, l), *rows, *ly))
        })
        .collect();
    let ours = |l: &str| {
        wires
            .iter()
            .any(|(w, _, _)| l.starts_with(&format!("Rw{w}_")) || l.starts_with(&format!("Cw{w}_")))
    };
    let mut out = String::new();
    let (mut dropped, mut sized) = (0, 0);
    for l in body.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let device = l.starts_with('N') && l.ends_with(" nfin=1") && f.len() > 5;
        let fins = device
            .then(|| {
                lines
                    .iter()
                    .find(|(u, _, _, _)| f[1..5].iter().any(|n| drives(n, u)))
                    .map(|y| y.2)
            })
            .flatten()
            .unwrap_or(1);
        if ours(l) {
            dropped += 1;
        } else if fins > 1 {
            sized += 1;
            out += &l.replace(" nfin=1", &format!(" nfin={fins}"));
            out.push('\n');
        } else {
            out += l;
            out.push('\n');
        }
    }
    if (bank.local > 1 || bank.global > 1) && sized == 0 {
        return Err("no line-driving device to size".into());
    }
    let want = wires.len() * (2 * PI_SECTIONS + 1);
    if dropped != want {
        return Err(format!("{dropped} bit line wire elements, not {want}"));
    }
    for (w, rows, ly) in &wires {
        out += &line_wire(*rows, ly, q)?.pi(w, &near(w), w).0;
    }
    Ok(out)
}

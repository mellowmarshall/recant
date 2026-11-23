//! Deck 1b of issue #419: one read port of the register file with N = 5
//! contexts, the barrel's thread select and its rows' word lines, and one
//! column's bit line shared by all [`ARMS`] rows (31 indices × 5
//! contexts).
//!
//! - **The rows.** [`ROWS`] real rows, contexts {0, 1} × indices {a, b}.
//!   Row `k`'s select is #410's thread-select stage, `ts<k> = idx ∧ thr`
//!   (an AND at level 0 on ideal index and thread lines: deck 2 measures
//!   the decoder that drives them), with its two Bennett copies (levels 1
//!   and 2) for the arms' reverse gates.
//! - **The word lines.** Each select drives its row's arm in each of the
//!   [`WORD`] columns (32 data bits and 2 park flags), so its load is a
//!   real word line's.
//! - **The columns.** Column 0 is the whole column: [`ARMS`] select-read
//!   arms ([`crate::lal2_select`], a design choice [I]: #20's ideal per-row
//!   gated clocks cannot share a bit line) on one bit line, the real rows'
//!   and [`ARMS`] − [`ROWS`] unselected rows' arms (their selects held at
//!   0, their ring nodes ideal), and one sense stage on `φ2`. Columns 1–33
//!   carry only the real rows' arms: they are the word lines' load.
//! - **The rest signal** holds every bit line at 0 while the port reads no
//!   row (the complement of the port's read enable, ideal here;
//!   [`crate::lal2_select`]).
//! - **The ring nodes are ideal** (`S_0`, `S_2` from #20's held values):
//!   the rings and their read-port load are deck 1a's.
//!
//! Every arm runs on the plain `φ1`/`φ3`, which pulse every cycle: the
//! unselected rows' clock load is column 0's energy in a cycle with no read.

use crate::lal2_chain::{Chain, Kind, Load, Op, Signal};
use crate::lal2_rf::{self as rf, CYCLES, READ_PH};

/// The real rows.
pub const ROWS: usize = 4;

/// The rows on column 0's bit line: 31 stored indices × 5 contexts.
pub const ARMS: usize = 31 * 5;

/// The columns a word line reaches: the word's 32 bits and its 2 park flags.
pub const WORD: usize = 34;

/// The reads: `(cycle, row)`.
pub const READS: [(usize, usize); 8] = [
    (2, 2),
    (5, 0),
    (6, 1),
    (7, 3),
    (10, 0),
    (11, 1),
    (12, 2),
    (13, 3),
];

/// Row `k`'s context and index.
pub fn row(k: usize) -> (usize, usize) {
    (k / 2, k % 2)
}

/// Row `k`'s select and its copies at levels 1, 2 (stages) and 3 (ideal).
pub fn select(k: usize) -> [String; 4] {
    ["", "x", "y", "z"].map(|s| format!("ts{k}{s}_"))
}

/// Column `j`'s bit line.
pub fn bit_line(j: usize) -> String {
    format!("bl{j}_")
}

/// The row read in cycle `c`, if any.
pub fn read_in(c: isize) -> Option<usize> {
    READS.iter().find(|r| r.0 as isize == c).map(|r| r.1)
}

/// Row `k`'s stored bit in column `j` in wave `c`: #20's held value, its
/// complement in the odd columns.
pub fn bit(k: usize, j: usize, c: isize) -> bool {
    rf::held(k, c) != (j % 2 == 1)
}

/// The column over [`CYCLES`] cycles, with `arms` rows on column 0's bit
/// line ([`ARMS`]; fewer: a shorter line, to see where it holds).
pub fn chain(arms: usize) -> Chain {
    let n = CYCLES + 2;
    let wave = |w: usize| w as isize - 1;
    let at = |f: &dyn Fn(isize) -> Option<bool>| (0..n).map(|w| f(wave(w))).collect::<Vec<_>>();
    let mut signals = Vec::new();
    let mut driven = |name: String, level: isize, values: Vec<Option<bool>>| {
        signals.push(Signal {
            name,
            level,
            kind: Kind::Driven,
            values,
        })
    };
    // the index lines a, b and the thread lines 0, 1: a read selects its
    // row's; a cycle with no read on this port selects another index, and
    // a context in turn (0, 1 or another)
    for i in 0..2 {
        let v = at(&|c| Some(read_in(c).is_some_and(|k| row(k).1 == i)));
        for (s, lv) in [("", -1), ("1", 1)] {
            driven(format!("ix{i}{s}_"), lv, v.clone());
        }
    }
    for x in 0..2 {
        let v = at(&|c| {
            Some(match read_in(c) {
                Some(k) => row(k).0 == x,
                None => c.rem_euclid(3) == x as isize,
            })
        });
        for (s, lv) in [("", -1), ("1", 1)] {
            driven(format!("th{x}{s}_"), lv, v.clone());
        }
    }
    for k in 0..ROWS {
        let v = at(&|c| Some(read_in(c) == Some(k)));
        driven(select(k)[3].clone(), 3, v);
        for (s, lv) in [("", 0), ("c", 2)] {
            driven(format!("s{k}{s}_"), lv, at(&|c| Some(rf::held(k, c))));
        }
    }
    for (s, lv) in [("", 0), ("c", 2)] {
        driven(format!("rest{s}_"), lv, at(&|c| Some(read_in(c).is_none())));
        driven(format!("off{s}_"), lv, at(&|_| Some(false)));
        for u in 0..2 {
            driven(format!("u{u}{s}_"), lv, at(&|_| Some(u == 1)));
        }
    }
    let stage =
        |name: String, level: isize, op: Op, fwd: Vec<String>, rev: Vec<String>, values| Signal {
            name,
            level,
            kind: Kind::Stage {
                op,
                fwd,
                rev,
                gated: None,
            },
            values,
        };
    for k in 0..ROWS {
        let (x, i) = row(k);
        let [s, s1, s2, s3] = select(k);
        let v = at(&|c| Some(read_in(c) == Some(k)));
        let (ix, th) = (format!("ix{i}"), format!("th{x}"));
        signals.push(stage(
            s.clone(),
            0,
            Op::And,
            vec![format!("{ix}_"), format!("{th}_")],
            vec![format!("{ix}1_"), format!("{th}1_")],
            v.clone(),
        ));
        signals.push(stage(
            s1.clone(),
            1,
            Op::Buf,
            vec![s],
            vec![s2.clone()],
            v.clone(),
        ));
        signals.push(stage(s2, 2, Op::Buf, vec![s1], vec![s3], v));
    }
    let mut loads = Vec::new();
    for j in 0..WORD {
        let node = |k: usize, rev: bool| {
            let base = format!("s{k}{}_", if rev { "c" } else { "" });
            if j % 2 == 1 { format!("~{base}") } else { base }
        };
        let (mut fwd, mut rev) = (Vec::new(), Vec::new());
        for k in 0..ROWS {
            fwd.extend([select(k)[0].clone(), node(k, false)]);
            rev.extend([select(k)[2].clone(), node(k, true)]);
        }
        let arms = if j == 0 { arms } else { ROWS };
        for a in ROWS..arms {
            fwd.extend(["off_".to_string(), format!("u{}_", a % 2)]);
            rev.extend(["offc_".to_string(), format!("u{}c_", a % 2)]);
        }
        fwd.push("rest_".into());
        rev.push("restc_".into());
        let values = at(&|c| read_in(c).map(|k| bit(k, j, c)));
        signals.push(stage(
            bit_line(j),
            READ_PH as isize,
            Op::Select(arms),
            fwd,
            rev,
            values,
        ));
        loads.push(Load {
            from: bit_line(j),
            ph: READ_PH + 1,
        });
    }
    Chain {
        signals,
        loads,
        extras: Vec::new(),
        cycles: CYCLES,
        domain: String::new(),
        balanced: false,
        symtree: false,
    }
}

/// The shorter line run beside the whole column: one context's 31 rows.
pub const SHORT: usize = 31;

/// The cycles with no read (from cycle 1).
pub fn idle() -> Vec<usize> {
    (1..CYCLES)
        .filter(|&c| read_in(c as isize).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_selects_one_row_at_a_time() {
        let c = chain(ARMS);
        c.check().unwrap();
        assert_eq!(c.loads.len(), WORD);
        assert_eq!(idle(), [1, 3, 4, 8, 9]);
        let Kind::Stage { op, fwd, .. } = &c.get("bl0_").unwrap().kind else {
            panic!()
        };
        assert_eq!((*op, fwd.len()), (Op::Select(ARMS), 2 * ARMS + 1));
        // every real row is read, with both values on the column
        let mut seen = [false; ROWS];
        let mut vals = Vec::new();
        for (cy, k) in READS {
            seen[k] = true;
            vals.push(bit(k, 0, cy as isize));
            // exactly one select is up in a read cycle
            let up = (0..ROWS)
                .filter(|&r| c.get(&select(r)[0]).unwrap().values[cy + 1] == Some(true))
                .count();
            assert_eq!(up, 1);
        }
        assert!(seen.iter().all(|x| *x) && vals.contains(&true) && vals.contains(&false));
        // a thread-select row sees every input pattern
        let mut pats = Vec::new();
        for w in 1..=CYCLES {
            for k in 0..ROWS {
                let (x, i) = row(k);
                let g = |n: &str| c.get(n).unwrap().values[w].unwrap();
                let p = (g(&format!("ix{i}_")), g(&format!("th{x}_")));
                if !pats.contains(&p) {
                    pats.push(p);
                }
            }
        }
        assert_eq!(pats.len(), 4);
    }
}

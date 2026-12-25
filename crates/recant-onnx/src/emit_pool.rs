//! The emitter's statements for the #968 stages. [`crate::emit`] puts them
//! into procedures.
//!
//! **Average pool, step table.** Output `j`'s procedure `mac<L>_<j>` adds
//! the int8 words of its window into the zero word `acc` (`acc += x_i`; a
//! padded tap reads nothing). The stage then searches the window's step
//! table, as a layer does, and uncalls the procedure, so `acc` is 0 again.
//! The table is over the raw sum: its zero point is folded into the
//! thresholds (`crate::pool`).
//!
//! **Tables of int8 words.** A residual `Add`'s output, and an average
//! pool output of 1 or 2 taps read by its table of ordered taps, is one
//! ROM read into its zero output word: `o ^= m[base + 128 + a]`, or `o ^=
//! m[base + 32896 + a * 256 + b]`, as `32896 = 128 * 256 + 128` puts the
//! int8 pair `(a, b)` at `256 (a + 128) + (b + 128)` in wrapping 32-bit
//! arithmetic. The statement reads only its inputs, which the stage never
//! writes, so it is its own inverse.

use crate::emit::{Bases, ProcWriter, write_requant};
use crate::pool::AvgPool;
use crate::requant::STEPS;
use crate::residual::TABLE;

/// The read of output `o` from the table at `t` of the int8 word `a`.
fn write_lut1(pw: &mut ProcWriter<'_>, o: &str, t: u32, a: &str) {
    let base = t + 128;
    pw.stmt(format_args!("{o} ^= m[{base} + {a}]"));
}

/// The read of output `o` from the table at `t` of the int8 words `a`
/// and `b`.
pub(crate) fn write_lut2(pw: &mut ProcWriter<'_>, o: &str, t: u32, a: &str, b: &str) {
    let base = t + 32896;
    pw.stmt(format_args!("{o} ^= m[{base} + {a} * 256 + {b}]"));
}

/// The procedures and body of the pool `p` (stage `l`, its blocks from
/// `b.t`, as [`AvgPool::blocks`] lays them out) from the words `ins` into
/// the output words `outs`. `rom` built the blocks, so they are not refused
/// here.
pub(crate) fn write_pool(
    helpers: &mut String,
    stage: &mut ProcWriter<'_>,
    p: &AvgPool,
    (l, b): (usize, Bases),
    ins: &[String],
    outs: &[String],
) {
    let (keys, key) = p.keys();
    let mut luts = Vec::with_capacity(keys.len());
    let mut at = Vec::with_capacity(keys.len());
    let mut cur = b.t;
    for &k in &keys {
        let is_lut = p.lut(k, l).unwrap_or(false);
        luts.push(is_lut);
        at.push(cur);
        let len = match is_lut {
            false => STEPS,
            true if k.0 == 1 => 256,
            true => TABLE,
        };
        cur += len as u32;
    }
    let win = &p.window;
    let max_taps = keys.iter().map(|k| k.0).max().unwrap_or(0);
    let mut taps: Vec<&str> = Vec::with_capacity(max_taps);
    for (j, o) in outs.iter().enumerate() {
        let (k, t) = (key[j], at[key[j]]);
        taps.clear();
        win.for_each_pool_tap(j, |i| taps.push(ins[i].as_str()));
        match (luts[k], taps.as_slice()) {
            (true, [a]) => write_lut1(stage, o, t, a),
            (true, [a, c]) => write_lut2(stage, o, t, a, c),
            _ => {
                let mut pw = ProcWriter::start(helpers, format_args!("mac{l}_{j}"));
                for v in &taps {
                    pw.stmt(format_args!("acc += {v}"));
                }
                pw.finish();
                stage.stmt(format_args!("call mac{l}_{j}"));
                write_requant(stage, o, t);
                stage.stmt(format_args!("uncall mac{l}_{j}"));
            }
        }
    }
}

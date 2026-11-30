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

use crate::emit::{Bases, requant};
use crate::pool::AvgPool;

/// The read of output `o` from the table at `t` of the int8 word `a`.
fn lut1(o: &str, t: u32, a: &str) -> String {
    format!("{o} ^= m[{} + {a}]", t + 128)
}

/// The read of output `o` from the table at `t` of the int8 words `a`
/// and `b`.
pub(crate) fn lut2(o: &str, t: u32, a: &str, b: &str) -> String {
    format!("{o} ^= m[{} + {a} * 256 + {b}]", t + 32896)
}

/// A pool's window-sum procedures (each name and body) and its stage
/// body.
pub(crate) type Pool = (Vec<(String, Vec<String>)>, Vec<String>);

/// The procedures and body of the pool `p` (stage `l`, its blocks from
/// `b.t`, as [`AvgPool::blocks`] lays them out) from the words `ins` into
/// the output words `outs`. `rom` built the blocks, so they are not refused
/// here.
pub(crate) fn pool_body(p: &AvgPool, l: usize, b: Bases, ins: &[String], outs: &[String]) -> Pool {
    let (keys, key) = p.keys();
    let lens: Vec<usize> = p
        .blocks(l)
        .map(|bs| bs.iter().map(Vec::len).collect())
        .unwrap_or_default();
    let at: Vec<u32> = lens
        .iter()
        .scan(b.t, |a, n| {
            let here = *a;
            *a += *n as u32;
            Some(here)
        })
        .collect();
    let (mut procs, mut body) = (Vec::new(), Vec::new());
    for (j, o) in outs.iter().enumerate() {
        let (k, t) = (key[j], at[key[j]]);
        let taps: Vec<&str> = p.taps(j).0.iter().map(|i| ins[*i].as_str()).collect();
        match (p.lut(keys[k], l).unwrap_or(false), taps.as_slice()) {
            (true, [a]) => body.push(lut1(o, t, a)),
            (true, [a, c]) => body.push(lut2(o, t, a, c)),
            _ => {
                let name = format!("mac{l}_{j}");
                procs.push((
                    name.clone(),
                    taps.iter().map(|v| format!("acc += {v}")).collect(),
                ));
                body.push(format!("call {name}"));
                requant(o, t, &mut body);
                body.push(format!("uncall {name}"));
            }
        }
    }
    (procs, body)
}

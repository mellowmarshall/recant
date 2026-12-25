//! A two-word `i64` `phi` (#1017, `crate::two64`), in the reading beside
//! four-word `i128` values (`crate::wide128_two`) and in the two-word
//! reading with slice capacities (#507): `%v = phi i64 [ a, %P ],
//! ...` is the two 32-bit phis `%v.lo = phi i32 [ a.lo, %P ], ...` and
//! `%v.hi = phi i32 [ a.hi, %P ], ...`, in that order, each value's words
//! from the same predecessor (`a.lo` and `a.hi` of a constant its low and
//! high 32 bits). The real program is `poly1305::mac`, whose accumulator
//! words of `%h` meet at its loop's header and after its loop
//! (`crate::local_region`), and `fir::filter_into`, whose accumulator
//! meets at its inner loop's header. recant-smt reads the same phis apart
//! (`llvm_two64_phi`) and states each as its pair of word phis.

use crate::error::Error;
use crate::llvm::Phi;
use crate::parse::{Open, Reader, parts};
use crate::two64_groups::Wide;

impl Reader<'_> {
    /// `phi` operands `rest` of value `%name` (line `line`) as two word
    /// phis in `b`: `false` when it is no `i64` phi.
    pub(crate) fn two_phi(
        &self,
        line: usize,
        name: &str,
        rest: &str,
        b: &mut Open,
    ) -> Result<bool, Error> {
        let open = rest.find('[').unwrap_or(rest.len());
        if rest[..open].split_whitespace().last() != Some("i64") {
            return Ok(false);
        }
        let bad = || self.syntax(line, "malformed phi entry");
        let (mut lo, mut hi) = (Vec::new(), Vec::new());
        for p in parts(&rest[open..]) {
            let inner = p.trim_start_matches('[').trim_end_matches(']');
            let [v, l] = parts(inner)[..] else {
                return Err(bad());
            };
            let l = l.strip_prefix('%').ok_or_else(bad)?.trim_matches('"');
            let w = match v.strip_prefix('%') {
                Some(n) => Wide::Local(n.trim_matches('"').to_string()),
                None => Wide::Const(v.parse::<i64>().map_err(|_| bad())? as u64),
            };
            lo.push((w.lo(), l.to_string()));
            hi.push((w.hi(), l.to_string()));
        }
        for (word, incoming) in [("lo", lo), ("hi", hi)] {
            b.phis.push(Phi {
                name: format!("{name}.{word}"),
                width: 32,
                incoming,
                line,
            });
        }
        Ok(true)
    }
}

//! Word arithmetic shared by both spatial pipelines.

use super::circuit::Island;
use std::fmt::Write;

/// Emit the same threshold function as the single-core ROM search.
/// Counting crossed steps embeds every threshold as a literal. Flipping
/// the sign bit turns the signed ordering into unsigned ordering.
impl Island {
    pub fn quantizer(&mut self, name: &str, table: &[i32]) {
        let mut body = String::from("q -= 128\n");
        for group in table.chunk_by(|a, b| a == b) {
            let key = group[0] as u32 ^ 0x8000_0000;
            let _ = write!(body, "q += ((acc ^ 0x80000000) >= {key}) as u32");
            if group.len() > 1 {
                let _ = write!(body, " * {}", group.len());
            }
            body.push('\n');
        }
        self.function(name, &body);
    }

    pub fn arithmetic(&mut self) {
        self.scalar("acc");
        self.scalar("q");
    }
}

pub(crate) fn tap(body: &mut String, dst: &str, x: &str, weight: i32) {
    if weight != 0 {
        let op = if weight < 0 { "-=" } else { "+=" };
        let _ = writeln!(body, "{dst} {op} {x} * {}", weight.unsigned_abs());
    }
}

/// First maximum wins. Comparing sign-flipped words also handles exact
/// i32 logits whose difference would overflow.
pub(crate) fn winner(values: &[String], i: usize) -> String {
    values
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(j, other)| {
            let op = if j < i { ">" } else { ">=" };
            format!("(({} ^ 0x80000000) {op} ({other} ^ 0x80000000))", values[i])
        })
        .collect::<Vec<_>>()
        .join(" && ")
}

/// The wrapped positive overflow lands in the lowest delta bytes,
/// and negative overflow lands in the highest -delta bytes. Those ranges
/// identify each inverse branch without keeping a carry bit.
pub(super) fn couple(body: &mut String, dst: &str, delta: &str) {
    let x = format!("({dst} as i32)");
    let d = format!("({delta} as i32)");
    let _ = writeln!(body, "{dst} += {delta}");
    let _ = writeln!(
        body,
        "if {x} >$ 127 {{ {dst} -= 256 }} fi ({d} >$ 0) && ({x} <$ ({d} - 128))"
    );
    let _ = writeln!(
        body,
        "if {x} <$ -128 {{ {dst} += 256 }} fi ({d} <$ 0) && ({x} >$ (127 + {d}))"
    );
}

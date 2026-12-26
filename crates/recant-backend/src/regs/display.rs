use super::{LAST_FREE, Layout};
use std::fmt;

impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (k, c) = (self.resident, self.cond().bits());
        if self.msize > 0 {
            write!(f, "program memory in data words 0..{}, ", self.msize)?;
        }
        if self.scratch {
            return write!(
                f,
                "variables in r1..r{k}, no condition register (no branch), temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link",
                self.first_temp()
            );
        }
        if !self.spilled {
            return write!(
                f,
                "variables in r1..r{k}, condition register r{c}, temporaries r{}..r{LAST_FREE}, r30 stack pointer, r31 link",
                c + 1
            );
        }
        let (n, words) = (self.vars, (self.vars - k) as u32);
        let identity = self.res[..k]
            .iter()
            .enumerate()
            .all(|(p, &v)| v as usize == p);
        let mut parts = if identity {
            let mut p = vec![format!("variables 0..{k} in r1..r{k}")];
            if words > 0 {
                let b = self.msize;
                p.push(format!(
                    "variables {k}..{n} in data words {}..={}",
                    b + 1,
                    b + words
                ));
            }
            p
        } else {
            let mut p = vec![format!(
                "resident variables {} in r1..r{k}",
                format_ranges(&self.res[..k])
            )];
            if words > 0 {
                let b = self.msize;
                p.push(format!(
                    "{words} spilled variables in data words {}..={}",
                    b + 1,
                    b + words
                ));
            }
            p
        };
        if self.slots > 0 {
            parts.push(format!(
                "temporary slots in data words {}..={}",
                self.slot(0),
                self.stack_start()
            ));
        }
        parts.push(format!(
            "condition register r{c}, pool r{}..r{}, address register r{LAST_FREE}, r30 stack pointer (past the frame in main when main calls), r31 link",
            c + 1,
            LAST_FREE - 1
        ));
        f.write_str(&parts.join(", "))
    }
}

fn format_ranges(vars: &[u16]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < vars.len() {
        let start = vars[i];
        let mut end = start;
        while i + 1 < vars.len() && vars[i + 1] == end + 1 {
            i += 1;
            end = vars[i];
        }
        if start == end {
            out.push(format!("{start}"));
        } else {
            out.push(format!("{start}..{}", u32::from(end) + 1));
        }
        i += 1;
    }
    out.join(", ")
}

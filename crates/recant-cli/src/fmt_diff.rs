//! Unified line diffs (`diff -u` form, three context lines) between a
//! source and its canonical formatting, found with Myers' O(ND) search.

use std::fmt::Write;

const CONTEXT: usize = 3;
const MAX_DIFF_D: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Same,
    Del,
    Ins,
}

/// The unified diff from `old` to `new`, both named `path`, or `""` when
/// they are equal.
pub(crate) fn unified(path: &str, old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let ops = edits(&a, &b);
    let mut out = format!(
        "--- {}\n+++ {}\n",
        header_path('a', path),
        header_path('b', path)
    );
    let (mut ai, mut bi, mut at) = (0, 0, 0);
    for (start, end) in hunks(&ops) {
        for op in &ops[at..start] {
            ai += usize::from(*op != Op::Ins);
            bi += usize::from(*op != Op::Del);
        }
        let span = &ops[start..end];
        let dels = span.iter().filter(|op| **op != Op::Ins).count();
        let ins = span.iter().filter(|op| **op != Op::Del).count();
        let _ = writeln!(out, "@@ -{} +{} @@", range(ai, dels), range(bi, ins));
        for op in span {
            let (mark, line) = match op {
                Op::Same => (' ', a[ai]),
                Op::Del => ('-', a[ai]),
                Op::Ins => ('+', b[bi]),
            };
            out.push(mark);
            out.push_str(line);
            if !line.ends_with('\n') {
                out.push_str("\n\\ No newline at end of file\n");
            }
            ai += usize::from(*op != Op::Ins);
            bi += usize::from(*op != Op::Del);
        }
        at = end;
    }
    out
}

fn range(start: usize, count: usize) -> String {
    match count {
        0 => format!("{start},0"),
        1 => format!("{}", start + 1),
        _ => format!("{},{count}", start + 1),
    }
}

fn hunks(ops: &[Op]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut last = None;
    for (i, op) in ops.iter().enumerate() {
        if *op == Op::Same {
            continue;
        }
        let end = (i + 1 + CONTEXT).min(ops.len());
        match (last, out.last_mut()) {
            (Some(prev), Some(hunk)) if i - prev - 1 <= 2 * CONTEXT => hunk.1 = end,
            _ => out.push((i.saturating_sub(CONTEXT), end)),
        }
        last = Some(i);
    }
    out
}

fn header_path(prefix: char, path: &str) -> String {
    let special = path
        .chars()
        .any(|c| c.is_ascii_whitespace() || matches!(c, '"' | '\\') || c.is_control());
    if !special {
        return format!("{prefix}/{path}");
    }
    let mut quoted = String::with_capacity(path.len() + 6);
    quoted.push('"');
    quoted.push(prefix);
    quoted.push('/');
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(quoted, "\\{:03o}", c as u32);
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn edits(a: &[&str], b: &[&str]) -> Vec<Op> {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mid_a = &a[prefix..a.len() - suffix];
    let mid_b = &b[prefix..b.len() - suffix];
    let (n, m) = (mid_a.len() as isize, mid_b.len() as isize);
    let max = (n + m) as usize;
    let limit = max.min(MAX_DIFF_D);
    let off = limit as isize + 1;
    let mut v = vec![0isize; 2 * limit + 3];
    let mut snaps: Vec<Vec<isize>> = Vec::new();
    let mut found = false;
    'search: for d in 0..=limit as isize {
        for k in (-d..=d).step_by(2) {
            let i = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) {
                v[i + 1]
            } else {
                v[i - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && mid_a[x as usize] == mid_b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                snaps.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
                found = true;
                break 'search;
            }
        }
        snaps.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
    }
    let mut ops = Vec::with_capacity(a.len() + b.len());
    ops.extend(std::iter::repeat_n(Op::Same, prefix));
    if !found {
        ops.extend(std::iter::repeat_n(Op::Del, mid_a.len()));
        ops.extend(std::iter::repeat_n(Op::Ins, mid_b.len()));
        ops.extend(std::iter::repeat_n(Op::Same, suffix));
        return ops;
    }
    let mut mid = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..snaps.len() as isize).rev() {
        let prev = &snaps[(d - 1) as usize];
        let at = |k: isize| prev[(k + d - 1) as usize];
        let k = x - y;
        let pk = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let px = at(pk);
        let py = px - pk;
        while x > px && y > py {
            mid.push(Op::Same);
            x -= 1;
            y -= 1;
        }
        mid.push(if x == px { Op::Ins } else { Op::Del });
        (x, y) = (px, py);
    }
    mid.extend(std::iter::repeat_n(Op::Same, x as usize));
    mid.reverse();
    ops.extend(mid);
    ops.extend(std::iter::repeat_n(Op::Same, suffix));
    ops
}

use std::fmt::Write;
use std::ops::Range;

const CONTEXT: usize = 3;
const MAX_DIFF_D: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Same,
    Del,
    Ins,
}

fn line_diff<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>, Vec<Op>) {
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let ops = edits(&a, &b);
    (a, b, ops)
}

#[doc = "Paired byte ranges for the changed runs, without unified diff context."]
pub(crate) fn changes(old: &str, new: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let (a, b, ops) = line_diff(old, new);
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    let (mut left, mut right) = (0, 0);
    let mut changes = Vec::new();
    for run in ops.chunk_by(|x, y| (*x == Op::Same) == (*y == Op::Same)) {
        let start = (left, right);
        for op in run {
            if *op != Op::Ins {
                left += a.next().unwrap().len();
            }
            if *op != Op::Del {
                right += b.next().unwrap().len();
            }
        }
        if run[0] != Op::Same {
            changes.push((start.0..left, start.1..right));
        }
    }
    changes
}

pub(crate) fn unified(path: &str, old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let (a, b, ops) = line_diff(old, new);
    let special = path
        .chars()
        .any(|c| c.is_ascii_whitespace() || matches!(c, '"' | '\\') || c.is_control());
    let cap = path.len().saturating_mul(2).saturating_add(16);
    let mut out = String::with_capacity(cap);
    out.push_str("--- ");
    write_header_path(&mut out, 'a', path, special);
    out.push_str("\n+++ ");
    write_header_path(&mut out, 'b', path, special);
    out.push('\n');
    let (mut ai, mut bi, mut at) = (0, 0, 0);
    for (start, end) in hunks(&ops) {
        for op in &ops[at..start] {
            ai += usize::from(*op != Op::Ins);
            bi += usize::from(*op != Op::Del);
        }
        let span = &ops[start..end];
        let dels = span.iter().filter(|op| **op != Op::Ins).count();
        let ins = span.iter().filter(|op| **op != Op::Del).count();
        out.push_str("@@ -");
        write_range(&mut out, ai, dels);
        out.push_str(" +");
        write_range(&mut out, bi, ins);
        out.push_str(" @@\n");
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

fn write_range(out: &mut String, start: usize, count: usize) {
    let _ = match count {
        0 => write!(out, "{start},0"),
        1 => write!(out, "{}", start + 1),
        _ => write!(out, "{},{count}", start + 1),
    };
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

fn write_header_path(out: &mut String, prefix: char, path: &str, special: bool) {
    if !special {
        out.push(prefix);
        out.push('/');
        out.push_str(path);
        return;
    }
    out.push('"');
    out.push(prefix);
    out.push('/');
    for c in path.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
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
    if mid_a.is_empty() || mid_b.is_empty() {
        let mut ops = Vec::with_capacity(a.len().max(b.len()));
        ops.extend(std::iter::repeat_n(Op::Same, prefix));
        ops.extend(std::iter::repeat_n(Op::Del, mid_a.len()));
        ops.extend(std::iter::repeat_n(Op::Ins, mid_b.len()));
        ops.extend(std::iter::repeat_n(Op::Same, suffix));
        return ops;
    }
    let (n, m) = (mid_a.len() as isize, mid_b.len() as isize);
    let max = (n + m) as usize;
    let limit = max.min(MAX_DIFF_D);
    let off = limit as isize + 1;
    let mut v = vec![0isize; 2 * limit + 3];
    let init = limit.min(32);
    let mut snaps = Vec::with_capacity(init * (init + 1) / 2);
    let mut found = None;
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
                found = Some(d);
                break 'search;
            }
            if d < limit as isize {
                snaps.push(x);
            }
        }
    }
    let mut ops = Vec::with_capacity(a.len() + b.len());
    ops.extend(std::iter::repeat_n(Op::Same, prefix));
    let Some(found_d) = found else {
        ops.extend(std::iter::repeat_n(Op::Del, mid_a.len()));
        ops.extend(std::iter::repeat_n(Op::Ins, mid_b.len()));
        ops.extend(std::iter::repeat_n(Op::Same, suffix));
        return ops;
    };
    let mut mid = Vec::with_capacity(mid_a.len() + mid_b.len());
    let (mut x, mut y) = (n, m);
    for d in (1..=found_d).rev() {
        let prev_d = d - 1;
        let base = (prev_d * (prev_d + 1) / 2) as usize;
        let prev = &snaps[base..base + prev_d as usize + 1];
        let at = |k: isize| prev[((k + prev_d) / 2) as usize];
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

#[cfg(test)]
mod tests {
    use super::*;

    fn apply<'a>(a: &[&'a str], b: &[&'a str], ops: &[Op]) -> (Vec<&'a str>, Vec<&'a str>) {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        let (mut ai, mut bi) = (0, 0);
        for op in ops {
            match op {
                Op::Same => {
                    assert_eq!(a[ai], b[bi]);
                    left.push(a[ai]);
                    right.push(b[bi]);
                    ai += 1;
                    bi += 1;
                }
                Op::Del => {
                    left.push(a[ai]);
                    ai += 1;
                }
                Op::Ins => {
                    right.push(b[bi]);
                    bi += 1;
                }
            }
        }
        assert_eq!((ai, bi), (a.len(), b.len()));
        (left, right)
    }

    #[test]
    fn edits_match_edge_cases() {
        assert!(edits(&[], &[]).is_empty());
        assert_eq!(unified("a.rc", "", ""), "");
        let same = ["a\n", "b\n", "c\n"];
        assert_eq!(edits(&same, &same), vec![Op::Same; 3]);
        assert_eq!(unified("a.rc", "a\nb\nc\n", "a\nb\nc\n"), "");
        assert_eq!(edits(&same, &[]), vec![Op::Del; 3]);
        let del_diff = "--- a/a.rc\n+++ b/a.rc\n@@ -1,3 +0,0 @@\n-a\n-b\n-c\n";
        assert_eq!(unified("a.rc", "a\nb\nc\n", ""), del_diff);
        assert_eq!(edits(&[], &same), vec![Op::Ins; 3]);
        let ins_diff = "--- a/a.rc\n+++ b/a.rc\n@@ -0,0 +1,3 @@\n+a\n+b\n+c\n";
        assert_eq!(unified("a.rc", "", "a\nb\nc\n"), ins_diff);
    }

    #[test]
    fn edits_match_interleaved_and_large_d() {
        use Op::{Del, Ins, Same};

        let a = ["a\n", "b\n", "c\n", "d\n", "e\n", "f\n"];
        let b = ["a\n", "x\n", "c\n", "y\n", "z\n", "e\n", "w\n"];
        let ops = edits(&a, &b);
        let want = [Same, Del, Ins, Same, Del, Ins, Ins, Same, Del, Ins];
        assert_eq!(ops, want);
        assert_eq!(apply(&a, &b, &ops), (a.to_vec(), b.to_vec()));
        let got = unified("a.rc", &a.concat(), &b.concat());
        let exp = concat!(
            "--- a/a.rc\n+++ b/a.rc\n@@ -1,6 +1,7 @@\n",
            " a\n-b\n+x\n c\n-d\n+y\n+z\n e\n-f\n+w\n"
        );
        assert_eq!(got, exp);

        let left_exact: Vec<String> = (0..512)
            .flat_map(|i| [format!("s{i}\n"), format!("a{i}\n")])
            .collect();
        let right_exact: Vec<String> = (0..512)
            .flat_map(|i| [format!("s{i}\n"), format!("b{i}\n")])
            .collect();
        let left_refs: Vec<&str> = left_exact.iter().map(String::as_str).collect();
        let right_refs: Vec<&str> = right_exact.iter().map(String::as_str).collect();
        let ops = edits(&left_refs, &right_refs);
        let (re_left, re_right) = apply(&left_refs, &right_refs, &ops);
        assert_eq!(re_left, left_refs);
        assert_eq!(re_right, right_refs);
        let same_n = ops.iter().filter(|op| **op == Same).count();
        let edit_n = ops.iter().filter(|op| **op != Same).count();
        assert_eq!(same_n, 512);
        assert_eq!(edit_n, MAX_DIFF_D);

        let left_over: Vec<String> = (0..600).map(|i| format!("a{i}\n")).collect();
        let right_over: Vec<String> = (0..600).map(|i| format!("b{i}\n")).collect();
        let left_refs: Vec<&str> = left_over.iter().map(String::as_str).collect();
        let right_refs: Vec<&str> = right_over.iter().map(String::as_str).collect();
        let ops = edits(&left_refs, &right_refs);
        assert_eq!(ops.len(), 1200);
        assert!(ops[..600].iter().all(|op| *op == Del));
        assert!(ops[600..].iter().all(|op| *op == Ins));
    }
}

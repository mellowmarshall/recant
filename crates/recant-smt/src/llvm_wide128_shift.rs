//! Constant (`%a, K`, 0..128, #1011) and variable (`%a, %b` with `%b` a
//! tracked `zext i32` local, #1536) right shifts `lshr`/`ashr i128` in the
//! checker's four-word reading (`crate::llvm_wide128`), written apart from
//! `recant_lift::wide128_shift`. The constant-shift real program is
//! `poly1305::limbs`; the variable-shift real program is `q16::round_shift`.
//!
//! For variable shifts (`Op::LshrVar`, `Op::AshrVar`), word `j` is `%v.wj`,
//! its `from` is the input word `%a.wj`, its `off` is the output lane `j`,
//! and `words[0].c` is the shift word index (`0`, i.e. `%b.w0`), matching
//! `crate::llvm_wide128_div`. [`var_lines`] emits a 7-stage total constant-
//! shift mask-XOR barrel shifter (stages 64, 32, 16, 8, 4, 2, 1).
//!
//! With `K = 32q + r`, `r < 32`, word `j` of the result is word `s = j +
//! q` of `%a` shifted right by `r`, the low `r` bits of word `s + 1` above
//! it: a [`Word`] with `from` the word `s`, `off` the shift `r` and `c`
//! the shift left `32 - r` of word `s + 1` (0 when `r` is 0 or `s` is 3).
//! A word past `%a`'s top (`s > 3`) is 0: `from` word 3, `off` 32. Its
//! lines, by those fields:
//!
//! - `off` 32 (and `c` 0): `%v.wj = and i32 %a.w3, 0`;
//! - `off` 0, `c` 0: `%v.wj = freeze i32 %from`;
//! - `c` 0: `%v.wj = lshr i32 %from, off`;
//! - else `%v.wj.t1 = lshr i32 %from, off`, `%v.wj.t2 = shl i32 %next,
//!   c`, `%v.wj = or i32 %v.wj.t1, %v.wj.t2`, `%next` the word after
//!   `from`.
//!
//! `crate::lift_wide128_shift` proves the group's words are the 128-bit
//! `lshr`'s.

use crate::llvm_wide128::{Group, Op, Word};

/// The group of `%v = lshr i128 %a, k`, or `None` for `k` of 128 or more.
pub(crate) fn group(v: String, a: String, k: u32) -> Option<Group> {
    if k >= 128 {
        return None;
    }
    let (q, r) = (k / 32, k % 32);
    let words = (0..4u32)
        .map(|j| {
            let s = j + q;
            let (from, off, c) = match s {
                4.. => (3, 32, 0),
                3 => (3, r, 0),
                _ if r == 0 => (s, 0, 0),
                _ => (s, r, 32 - r),
            };
            Word {
                name: format!("{v}.w{j}"),
                from: format!("{a}.w{from}"),
                off,
                c,
            }
        })
        .collect();
    Some(Group {
        op: Op::Lshr(k),
        value: v,
        operand: a,
        words,
    })
}

/// The word of `%a` after word `from` (`%a.wK` to `%a.wK+1`).
pub(crate) fn next(a: &str, from: &str) -> Option<String> {
    let k = from
        .strip_prefix(a)?
        .strip_prefix(".w")?
        .parse::<u32>()
        .ok()?;
    Some(format!("{a}.w{}", k + 1))
}

/// The 32-bit lines of the `lshr` group `g`.
pub(crate) fn lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for w in &g.words {
        let (n, from) = (&w.name, &w.from);
        match (w.off, w.c) {
            (32, 0) => out.push(format!("  %{n} = and i32 %{from}, 0")),
            (0, 0) => out.push(format!("  %{n} = freeze i32 %{from}")),
            (off, 0) => out.push(format!("  %{n} = lshr i32 %{from}, {off}")),
            (off, c) => {
                let up = next(&g.operand, from).unwrap_or_default();
                out.push(format!("  %{n}.t1 = lshr i32 %{from}, {off}"));
                out.push(format!("  %{n}.t2 = shl i32 %{up}, {c}"));
                out.push(format!("  %{n} = or i32 %{n}.t1, %{n}.t2"));
            }
        }
    }
    out
}

/// The group of `%v = ashr i128 %a, k`, or `None` for `k` of 128 or more.
pub(crate) fn ashr_group(v: String, a: String, k: u32) -> Option<Group> {
    if k >= 128 {
        return None;
    }
    let (q, r) = (k / 32, k % 32);
    let words = (0..4u32)
        .map(|j| {
            let s = j + q;
            let (from, off, c) = match s {
                4.. => (3, 32, 0),
                3 => (3, r, 0),
                _ if r == 0 => (s, 0, 0),
                _ => (s, r, 32 - r),
            };
            Word {
                name: format!("{v}.w{j}"),
                from: format!("{a}.w{from}"),
                off,
                c,
            }
        })
        .collect();
    Some(Group {
        op: Op::Ashr(k),
        value: v,
        operand: a,
        words,
    })
}

/// The 32-bit lines of the `ashr` group `g`.
pub(crate) fn ashr_lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for w in &g.words {
        let (n, from) = (&w.name, &w.from);
        match (w.off, w.c) {
            (32, 0) => out.push(format!("  %{n} = ashr i32 %{from}, 31")),
            (0, 0) => out.push(format!("  %{n} = freeze i32 %{from}")),
            (off, 0) => out.push(format!("  %{n} = ashr i32 %{from}, {off}")),
            (off, c) => {
                let up = next(&g.operand, from).unwrap_or_default();
                out.push(format!("  %{n}.t1 = lshr i32 %{from}, {off}"));
                out.push(format!("  %{n}.t2 = shl i32 %{up}, {c}"));
                out.push(format!("  %{n} = or i32 %{n}.t1, %{n}.t2"));
            }
        }
    }
    out
}

pub(crate) fn var_group(v: &str, a: &str, b: &str, arith: bool) -> Group {
    let words = (0..4u32)
        .map(|j| Word {
            name: format!("{v}.w{j}"),
            from: format!("{a}.w{j}"),
            off: j,
            c: 0,
        })
        .collect();
    let op = if arith {
        Op::AshrVar(b.to_string())
    } else {
        Op::LshrVar(b.to_string())
    };
    Group {
        op,
        value: v.to_string(),
        operand: a.to_string(),
        words,
    }
}

pub(crate) fn var_stage_lines(g: &Group, k: u32) -> Vec<String> {
    let (arith, b) = match &g.op {
        Op::LshrVar(b) => (false, b.as_str()),
        Op::AshrVar(b) => (true, b.as_str()),
        _ => return Vec::new(),
    };
    if g.words.len() != 4 || g.words.iter().any(|w| w.off >= 4 || w.c >= 4) {
        return Vec::new();
    }
    let v = &g.value;
    let sw = format!("{b}.w{}", g.words[0].c);
    let mut out = Vec::new();
    let cur: [String; 4] = if k == 64 {
        std::array::from_fn(|j| g.words[j].from.clone())
    } else {
        let prev = k * 2;
        std::array::from_fn(|j| format!("{v}.s{prev}.w{j}"))
    };
    if arith && k == 64 {
        out.push(format!("  %{v}.sign = ashr i32 %{}, 31", cur[3]));
    }
    let sign = format!("{v}.sign");
    let p = format!("{v}.s{k}");
    let mask = format!("{p}.m");
    out.push(format!("  %{p}.b = and i32 %{sw}, {k}"));
    out.push(format!("  %{p}.c = icmp ne i32 %{p}.b, 0"));
    out.push(format!("  %{mask} = sext i1 %{p}.c to i32"));
    let shifted: [Option<String>; 4] = match k {
        64 => [
            Some(cur[2].clone()),
            Some(cur[3].clone()),
            arith.then(|| sign.clone()),
            arith.then(|| sign.clone()),
        ],
        32 => [
            Some(cur[1].clone()),
            Some(cur[2].clone()),
            Some(cur[3].clone()),
            arith.then(|| sign.clone()),
        ],
        _ => {
            for j in 0..3 {
                out.push(format!("  %{p}.l{j} = lshr i32 %{}, {k}", cur[j]));
                out.push(format!("  %{p}.h{j} = shl i32 %{}, {}", cur[j + 1], 32 - k));
                out.push(format!("  %{p}.r{j} = or i32 %{p}.l{j}, %{p}.h{j}"));
            }
            let top = if arith { "ashr" } else { "lshr" };
            out.push(format!("  %{p}.r3 = {top} i32 %{}, {k}", cur[3]));
            std::array::from_fn(|j| Some(format!("{p}.r{j}")))
        }
    };
    let next: [String; 4] = std::array::from_fn(|j| {
        if k == 1 {
            g.words[j].name.clone()
        } else {
            format!("{p}.w{j}")
        }
    });
    for j in 0..4 {
        let lane = if k == 1 { g.words[j].off as usize } else { j };
        match &shifted[lane] {
            Some(s) => {
                out.push(format!("  %{p}.d{j} = xor i32 %{}, %{s}", cur[lane]));
                out.push(format!("  %{p}.a{j} = and i32 %{p}.d{j}, %{mask}"));
                out.push(format!(
                    "  %{} = xor i32 %{}, %{p}.a{j}",
                    next[j], cur[lane]
                ));
            }
            None => {
                out.push(format!("  %{p}.a{j} = and i32 %{}, %{mask}", cur[lane]));
                out.push(format!(
                    "  %{} = xor i32 %{}, %{p}.a{j}",
                    next[j], cur[lane]
                ));
            }
        }
    }
    out
}

pub(crate) fn var_lines(g: &Group) -> Vec<String> {
    let mut out = Vec::new();
    for k in [64u32, 32, 16, 8, 4, 2, 1] {
        out.extend(var_stage_lines(g, k));
    }
    out
}

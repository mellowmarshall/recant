//! Fixed arrays walked on their constants (#1031): trusted code, written
//! apart from the lifter's walk (`recant_lift::fixed`, whose module
//! documentation states the rules both keep). `aes128::expand_key`'s
//! pointer iterators over local `[176 x i8]` arrays (a `null` niche,
//! `select ptr null`, `llvm.memset`, a copy into its return slot, a
//! guarded `slice_index_fail`) and `aes128::round`'s stores in a block
//! that branches on `last` are rewritten, before the fold and the local
//! arrays' pass (`crate::llvm_body`), into lines the reading takes: the
//! caller's words loaded once, integer code, `phi`s at the joins of
//! branches on data, each stored word stored once at the return. The two
//! readers' texts are equal byte for byte (the parity test,
//! `tests/certs/aes_round_expand.rs`).
//!
//! Here: which functions the walk takes, their blocks parsed
//! ([`crate::llvm_fixed_ins`]), each block's immediate post-dominator
//! (the join of a branch on data), the parameters as arrays and values,
//! and the text written ([`crate::llvm_fixed_walk`],
//! [`crate::llvm_fixed_mem`]).

use crate::llvm_fixed_mem::{Arr, Text, V};
use crate::llvm_fixed_walk::{Block, Walker};
use crate::llvm_target::Target;
use std::collections::{BTreeSet, HashMap};

/// Numbered lines.
pub type Lines = Vec<(usize, String)>;

/// A block as read: its label and its lines (number, text).
type Raw = (String, Vec<(usize, String)>);

/// The labels of terminator text `t` (each word after `label`).
fn labels_of(t: &str) -> Vec<&str> {
    let w: Vec<&str> = t.split_whitespace().collect();
    (1..w.len())
        .filter(|&i| w[i - 1] == "label")
        .map(|i| w[i].trim_end_matches(',').trim_start_matches('%'))
        .collect()
}

/// `fx.*` or `u<digits>.*`: a name the walk makes.
fn made(name: &str) -> bool {
    if name.starts_with("fx.") {
        return true;
    }
    match name
        .strip_prefix('u')
        .and_then(|r| r.find('.').map(|d| &r[..d]))
    {
        Some(d) => !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

/// The blocks of `lines`, each line with its text (after the tail);
/// `None` when a tail is not attachments or a line comes before the first
/// label (the walk does not take the function then).
fn read_blocks(lines: &[(usize, String)]) -> Option<Vec<Raw>> {
    let mut out: Vec<Raw> = Vec::new();
    for (n, raw) in lines {
        let t = crate::llvm_tail::text(raw).ok()?;
        if t.trim().is_empty() || t.trim().starts_with("#dbg_") {
            continue;
        }
        if t == "}" {
            break;
        }
        match (!t.starts_with(' ')).then(|| t.strip_suffix(':')).flatten() {
            Some(l) => out.push((l.to_string(), Vec::new())),
            None => out.last_mut()?.1.push((*n, t.trim().to_string())),
        }
    }
    Some(out)
}

/// Does the walk take these blocks of the function of `head` (the
/// lifter's module documentation)?
fn takes(head: &str, bs: &[Raw]) -> bool {
    let texts: Vec<&str> = bs
        .iter()
        .flat_map(|b| b.1.iter().map(|l| l.1.as_str()))
        .collect();
    let null = |t: &str| t.split_whitespace().any(|w| ["null", "null,"].contains(&w));
    // a `select` arm `undef` (#1025), never a debug record's
    let undef = |t: &str| {
        let w: Vec<&str> = t.split_whitespace().collect();
        w.get(2) == Some(&"select") && w.iter().any(|x| *x == "undef" || *x == "undef,")
    };
    let constant_branch = |t: &str| {
        ["br i1 true,", "br i1 false,"]
            .iter()
            .any(|b| t.starts_with(b))
    };
    if texts
        .iter()
        .any(|t| null(t) || undef(t) || constant_branch(t))
    {
        return true;
    }
    if local_loop(bs, &texts) {
        return true;
    }
    let index: HashMap<&str, usize> = bs
        .iter()
        .enumerate()
        .map(|(i, b)| (b.0.as_str(), i))
        .collect();
    for (i, b) in bs.iter().enumerate() {
        let end = b.1.last().map_or("", |l| l.1.as_str());
        if labels_of(end)
            .iter()
            .any(|l| index.get(l).is_none_or(|&j| j <= i))
        {
            return false;
        }
    }
    // the pointer parameters, then each `getelementptr` of one of these by
    // a literal index, in text order
    let mut at_constant: BTreeSet<String> = ptr_params(head);
    for t in &texts {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let w: Vec<&str> = rhs.split_whitespace().collect();
        if w.first() != Some(&"getelementptr") {
            continue;
        }
        let base = w
            .iter()
            .skip_while(|x| **x != "ptr")
            .nth(1)
            .map(|b| b.trim_end_matches(','));
        let literal = w.last().is_some_and(|i| i.parse::<i64>().is_ok());
        if literal && base.is_some_and(|b| at_constant.contains(b)) {
            at_constant.insert(d.trim().to_string());
        }
    }
    has_tagged_sret(head)
        || reads_sret(head, &texts)
        || bs.iter().any(|b| {
            b.1.last().is_some_and(|l| l.1.starts_with("br "))
                && b.1.iter().any(|(_, t)| {
                    let w: Vec<&str> = t.split_whitespace().collect();
                    w.first() == Some(&"store")
                        && w.get(4)
                            .is_some_and(|p| at_constant.contains(p.trim_end_matches(',')))
                })
        })
}

/// Does `texts` load from an `sret([N x i8])` parameter (or a constant-offset
/// GEP of it), as `x25519::clamp_scalar` does after `llvm.memcpy`?
fn reads_sret(head: &str, texts: &[&str]) -> bool {
    let Some(slot) = sret_param(head) else {
        return false;
    };
    let mut ptrs = BTreeSet::from([slot]);
    for &t in texts {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let w: Vec<&str> = rhs.split_whitespace().collect();
        if w.first() == Some(&"getelementptr") {
            let base = w
                .iter()
                .skip_while(|x| **x != "ptr")
                .nth(1)
                .map(|b| b.trim_end_matches(','));
            let literal = w.last().is_some_and(|i| i.parse::<i64>().is_ok());
            if literal && base.is_some_and(|b| ptrs.contains(b)) {
                ptrs.insert(d.trim().to_string());
            }
        } else if w.first() == Some(&"load")
            && w.get(3)
                .map(|p| p.trim_end_matches(','))
                .is_some_and(|p| ptrs.contains(p))
        {
            return true;
        }
    }
    false
}

fn sret_param(head: &str) -> Option<String> {
    let at = head.find('@')?;
    let open = at + head[at..].find('(')?;
    let inner = crate::llvm_ir::parens(head, open).ok()?;
    crate::llvm_ir::split_top(inner).into_iter().find_map(|p| {
        let w: Vec<&str> = p.split_whitespace().collect();
        (w.first() == Some(&"ptr") && p.contains(" sret(["))
            .then(|| {
                w.last()
                    .filter(|x| x.starts_with('%'))
                    .map(|x| (*x).to_string())
            })
            .flatten()
    })
}

/// Does `bs` have a local `alloca [N x i8]` paired with either an
/// `llvm.memset` on a derived `getelementptr` into it or a constant-global
/// `getelementptr` alongside a self-loop whose back-edge is on the false arm?
fn local_loop(bs: &[Raw], texts: &[&str]) -> bool {
    let mut allocas = BTreeSet::new();
    let mut geps = BTreeSet::new();
    let mut global_gep = false;
    for &t in texts {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        if rhs.starts_with("alloca [") && rhs.contains(" x i8]") {
            allocas.insert(d.trim().to_string());
            continue;
        }
        let w: Vec<&str> = rhs.split_whitespace().collect();
        if w.first() != Some(&"getelementptr") {
            continue;
        }
        let base = w
            .iter()
            .skip_while(|x| **x != "ptr")
            .nth(1)
            .map(|b| b.trim_end_matches(','));
        if let Some(b) = base {
            if b.starts_with('@') {
                global_gep = true;
            } else if allocas.contains(b) || geps.contains(b) {
                geps.insert(d.trim().to_string());
            }
        }
    }
    if allocas.is_empty() {
        return false;
    }
    let memset_gep = texts.iter().any(|t| {
        t.contains("@llvm.memset.p0.")
            && t.find('(')
                .and_then(|o| crate::llvm_ir::parens(t, o).ok())
                .and_then(|inner| crate::llvm_ir::split_top(inner).into_iter().next())
                .and_then(|arg| arg.split_whitespace().last())
                .is_some_and(|p| geps.contains(p))
    });
    let false_self = bs.iter().any(|(lbl, ins)| {
        ins.last()
            .filter(|(_, t)| t.starts_with("br i1 "))
            .is_some_and(|(_, t)| {
                let ls = labels_of(t);
                ls.len() == 2 && ls[1] == lbl.as_str() && ls[0] != lbl.as_str()
            })
    });
    let local_i128 = texts.iter().any(|t| {
        let w: Vec<&str> = t.split_whitespace().collect();
        w.first() == Some(&"store")
            && w.get(1) == Some(&"i128")
            && w.get(4)
                .map(|p| p.trim_end_matches(','))
                .is_some_and(|p| allocas.contains(p) || geps.contains(p))
    });
    memset_gep || (global_gep && false_self) || local_i128
}

/// Each block's immediate post-dominator, by sets over the blocks that
/// end in `ret` (a block that reaches none post-dominates by every block).
fn joins(bs: &[Raw]) -> Vec<Option<usize>> {
    let n = bs.len();
    let words = n.div_ceil(64);
    let index: HashMap<&str, usize> = bs
        .iter()
        .enumerate()
        .map(|(i, b)| (b.0.as_str(), i))
        .collect();
    let ends: Vec<&str> = bs
        .iter()
        .map(|b| b.1.last().map_or("", |l| l.1.as_str()))
        .collect();
    let next: Vec<Vec<usize>> = ends
        .iter()
        .map(|t| {
            labels_of(t)
                .iter()
                .filter_map(|l| index.get(l).copied())
                .collect()
        })
        .collect();
    let mut all = vec![!0u64; words];
    if let Some(tail) = all.last_mut()
        && !n.is_multiple_of(64)
    {
        *tail = (1u64 << (n % 64)) - 1;
    }
    let mut set: Vec<Vec<u64>> = (0..n)
        .map(|b| {
            if ends[b].starts_with("ret") {
                let mut row = vec![0u64; words];
                row[b / 64] |= 1u64 << (b % 64);
                row
            } else {
                all.clone()
            }
        })
        .collect();
    let mut moved = true;
    while moved {
        moved = false;
        for b in (0..n)
            .rev()
            .filter(|&b| !ends[b].starts_with("ret") && !next[b].is_empty())
        {
            for w in 0..words {
                let mut acc = !0u64;
                for &x in &next[b] {
                    acc &= set[x][w];
                }
                if w == b / 64 {
                    acc |= 1u64 << (b % 64);
                }
                if acc != set[b][w] {
                    set[b][w] = acc;
                    moved = true;
                }
            }
        }
    }
    let lens: Vec<usize> = set
        .iter()
        .map(|row| row.iter().map(|w| w.count_ones() as usize).sum())
        .collect();
    (0..n)
        .map(|b| {
            let mut best: Option<usize> = None;
            for d in 0..n {
                if d != b
                    && (set[b][d / 64] & (1u64 << (d % 64))) != 0
                    && lens[d] < n
                    && best.is_none_or(|x| lens[d] > lens[x])
                {
                    best = Some(d);
                }
            }
            best
        })
        .collect()
}

/// Optional `initializes((lo, hi))` attribute range on parameter `p`,
/// validated against `size`.
fn init_range(p: &str, size: u32) -> Result<Option<(u32, u32)>, String> {
    let Some((_, rest)) = p.split_once(" initializes((") else {
        return Ok(None);
    };
    let (inner, _) = rest
        .split_once("))")
        .ok_or_else(|| "malformed `initializes` attribute".to_string())?;
    let (lo, hi) = inner
        .split_once(',')
        .ok_or_else(|| "malformed `initializes` attribute".to_string())?;
    let lo = lo
        .trim()
        .parse::<u32>()
        .map_err(|_| "malformed `initializes` attribute".to_string())?;
    let hi = hi
        .trim()
        .parse::<u32>()
        .map_err(|_| "malformed `initializes` attribute".to_string())?;
    if lo >= hi || hi > size {
        return Err(format!(
            "invalid `initializes(({lo}, {hi}))` for {size} bytes"
        ));
    }
    Ok(Some((lo, hi)))
}

/// Names (`%name`) of `ptr ... dereferenceable(N)` parameters of `head`,
/// independent of `initializes` validation so `rewrite` rejects bad ranges.
fn ptr_params(head: &str) -> BTreeSet<String> {
    let Some(at) = head.find('@') else {
        return BTreeSet::new();
    };
    let Some(open) = head[at..].find('(').map(|o| at + o) else {
        return BTreeSet::new();
    };
    let Ok(inner) = crate::llvm_ir::parens(head, open) else {
        return BTreeSet::new();
    };
    crate::llvm_ir::split_top(inner)
        .into_iter()
        .filter_map(|p| {
            let w: Vec<&str> = p.split_whitespace().collect();
            let has_deref = w.iter().any(|x| {
                x.strip_prefix("dereferenceable(")
                    .and_then(|r| r.strip_suffix(')'))
                    .and_then(|s| s.parse::<u32>().ok())
                    .is_some()
            });
            (w.first() == Some(&"ptr") && has_deref)
                .then(|| {
                    w.last()
                        .filter(|x| x.starts_with('%'))
                        .map(|x| (*x).to_string())
                })
                .flatten()
        })
        .collect()
}

fn has_tagged_sret(head: &str) -> bool {
    let Some(at) = head.find('@') else {
        return false;
    };
    let Some(open) = head[at..].find('(').map(|o| at + o) else {
        return false;
    };
    let Ok(inner) = crate::llvm_ir::parens(head, open) else {
        return false;
    };
    crate::llvm_ir::split_top(inner).into_iter().any(|p| {
        let w: Vec<&str> = p.split_whitespace().collect();
        let size = w.iter().find_map(|x| {
            x.strip_prefix("dereferenceable(")?
                .strip_suffix(')')?
                .parse::<u32>()
                .ok()
        });
        w.first() == Some(&"ptr")
            && w.contains(&"writeonly")
            && p.contains(" sret([")
            && size.is_some_and(|s| 1 < s && init_range(p, s).ok().flatten() == Some((0, 1)))
    })
}

/// The parameters of `head`: arrays and integer values.
fn params(head: &str) -> Result<(Vec<Arr>, HashMap<String, V>), String> {
    let at = head.find('@').ok_or("no symbol")?;
    let open = at + head[at..].find('(').ok_or("no parameters")?;
    let inner = crate::llvm_ir::parens(head, open)?;
    let (mut arrs, mut vals) = (Vec::new(), HashMap::new());
    for p in crate::llvm_ir::split_top(inner) {
        let w: Vec<&str> = p.split_whitespace().collect();
        let name = w
            .last()
            .and_then(|x| x.strip_prefix('%'))
            .ok_or("a parameter with no name")?
            .to_string();
        let size = w.iter().find_map(|x| {
            x.strip_prefix("dereferenceable(")
                .and_then(|r| r.strip_suffix(')'))
        });
        if w[0] == "ptr" {
            let size = size.and_then(|s| s.parse().ok()).ok_or_else(|| {
                format!("a pointer parameter `%{name}` with no `dereferenceable` size")
            })?;
            let (ro, wo) = (w.contains(&"readonly"), w.contains(&"writeonly"));
            let init = init_range(p, size)?;
            let tagged = wo && p.contains(" sret([") && init == Some((0, 1)) && 1 < size;
            arrs.push(Arr {
                name,
                size,
                local: false,
                ro,
                wo,
                tagged,
                init: None,
            });
            continue;
        }
        let bits = if w[0] == "i128" {
            128
        } else {
            crate::llvm_fixed_ins::int_type(w[0])
                .ok_or_else(|| format!("a parameter of type `{}`", w[0]))?
        };
        vals.insert(name.clone(), V::T(format!("%{name}"), bits));
    }
    Ok((arrs, vals))
}

/// The lines after the `define` line `head` rewritten by the walk, from
/// the first line's number; `Ok(None)` when the walk does not take them.
pub fn rewrite(
    ir: &str,
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Lines>, String> {
    let first = lines.first().map_or(0, |l| l.0);
    if crate::llvm_tag_join::nested(head, lines) {
        return Ok(None);
    }
    let Some(raw) = read_blocks(lines).filter(|r| !r.is_empty() && takes(head, r)) else {
        return Ok(None);
    };
    if let Some((n, _)) = raw.iter().flat_map(|b| &b.1).find(|l| l.1.contains('"')) {
        return Err(format!(
            "line {n}: a quoted name or string in a function the walk takes"
        ));
    }
    let named = |x: &str| format!("a name `%{x}` the walk would make");
    for (n, t) in raw.iter().flat_map(|b| &b.1) {
        if let Some((_, _, x)) = crate::llvm_trip_fold::names(t)
            .into_iter()
            .find(|x| made(x.2))
        {
            return Err(format!("line {n}: {}", named(x)));
        }
    }
    let heads: Vec<&str> = crate::llvm_trip_fold::names(head)
        .into_iter()
        .map(|x| x.2)
        .collect();
    if let Some(x) = raw
        .iter()
        .map(|b| b.0.as_str())
        .chain(heads)
        .find(|x| made(x))
    {
        return Err(format!("line {first}: {}", named(x)));
    }
    let raw = crate::llvm_fixed_outline::outline(ir, head, raw);
    let (arrs, mut vals) = params(head).map_err(|e| format!("line {first}: {e}"))?;
    for (k, a) in arrs.iter().enumerate() {
        vals.insert(a.name.clone(), V::P(k, 0));
    }
    let join = joins(&raw);
    let blocks: Vec<Block> = raw
        .into_iter()
        .map(|(label, ls)| Block {
            label,
            lines: ls
                .into_iter()
                .map(|(n, t)| {
                    let ins = crate::llvm_fixed_ins::parse(&t);
                    (n, t, ins)
                })
                .collect(),
        })
        .collect();
    let mut w = Walker::new(ir, &blocks, join, arrs, Text::new(target.usize_type()));
    w.start(vals)?;
    let mut out = Vec::new();
    for (label, ls) in &w.text.blocks {
        out.push(format!("{label}:"));
        out.extend(ls.iter().cloned());
    }
    out.push("}".into());
    Ok(Some((first..).zip(out).collect()))
}

/// The text of `@symbol` in `ir` after the inliner and the walk, one line
/// each, the `define` line first (`None`: the walk does not take it): the
/// lifter's walk writes the same (`recant_lift::fixed::walked`).
pub fn walked(ir: &str, symbol: &str) -> Result<Option<Vec<String>>, String> {
    let target = crate::llvm_gate_text::gate(ir)?.target();
    let lines = crate::llvm_inline::inlined(ir, symbol)?;
    let at = ir.lines().position(|l| l == lines[0]).unwrap_or(0);
    let numbered: Lines = (at + 2..).zip(lines[1..].iter().cloned()).collect();
    Ok(rewrite(ir, &lines[0], &numbered, target)?.map(|w| {
        std::iter::once(lines[0].clone())
            .chain(w.into_iter().map(|(_, l)| l))
            .collect()
    }))
}

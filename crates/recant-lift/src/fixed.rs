//! Fixed arrays walked on their constants (#1031): `aes128::expand_key`'s
//! pointer iterators over its local `[176 x i8]` arrays (an `Option`
//! niche compared with `null`, `select ptr null`, `llvm.memset` of 176
//! bytes, a copy into its return slot, a guarded `slice_index_fail`) and
//! `aes128::round`'s `&mut [u8; 16]` stored in a block that branches on
//! `last`. The pass rewrites such a function's lines, before the fold and
//! the local arrays' pass (`crate::parse_body`), into lines of the forms
//! the reader already takes: the caller's words loaded once, integer code,
//! `phi`s at the joins of branches on data, and every stored word stored
//! once at the return. recant-smt rewrites apart (`llvm_fixed`); a test
//! holds the two texts byte for byte equal.
//!
//! **Which functions.** One whose body has the word `null` (or `null,`)
//! in an instruction, a `select` with an arm `undef` (#1025; not a debug
//! record's `undef`), or a branch on `true` or `false` (an inlined `i1`
//! argument, #1025), or, with no branch to a block at or before its own
//! (text order: so no loop), a `store` in a block that ends in `br` into
//! a pointer parameter itself or a `getelementptr` of one by a literal
//! index (recursively). No function either reader took before has any
//! (the gate refused `null`, and before #1025 an `undef` arm and a branch
//! on a constant; the reading a store at a constant offset in a block that
//! branches; a store at a run-time index, #387, is not one). A
//! function whose lines do not parse into labelled blocks is not taken,
//! nor one the tagged slot's join takes first (`crate::tag_join::nested`,
//! #1224: a slot joined from three arms or more).
//!
//! **The walk.** From the entry block, block by block, with every value
//! known: a constant, a pointer into an array (a parameter `ptr ...
//! dereferenceable(N)` of `N` bytes, or `alloca [N x i8]`) at a byte
//! offset, `null`, or a value of the text written. An instruction whose
//! operands are all constants or pointers is evaluated (`crate::fixed_val`:
//! a flag the constants violate refused by name); any other is written,
//! its operands replaced by their texts, its value named `u<k>.<v>` on the
//! `k`-th line the walk writes for `%v`, from 0 (`<v>` itself on the
//! first, `crate::trip_fold::copy_name`). `getelementptr [inbounds] [nuw] i8|[S
//! x i8], ptr P, IX K` moves a pointer by `K * S` bytes (a run-time `K`
//! refused; `inbounds` inside `[0, N]`, `nuw` with `K >= 0`, else refused).
//! `icmp eq|ne ptr P, Q` (`Q` also `null`) compares the two, each `null`
//! or a pointer inside `[0, N]` of its array (one outside refused; #1025:
//! two pointers into one array compare their offsets, into two arrays are
//! refused by name); `select` on a constant picks, an `undef` arm too
//! (#1025: a value whose every use is refused; a `select` of `undef` on a
//! value of the text is refused); a `phi` takes the edge's value.
//! A branch on a constant follows it; the walk ends at the one `ret`.
//! `unreachable` and any call but the intrinsics below and a pure scalar
//! call (`crate::scall`, written) are refused when the walk reaches them:
//! a guarded panic is never reached. At most 4,096 blocks run and 16,384
//! lines are written, else refused.
//!
//! **Memory** (`crate::fixed_mem`). `load iW` and `store iW` of `W / 8`
//! bytes inside the array; `llvm.memset` (`i8 B`, constant length),
//! `llvm.memcpy` between two arrays (a caller's byte the walk has not
//! seen read by a `load i8` there, #1025), `llvm.lifetime.start|end` of a local
//! array (its bytes unset). A load of bytes the caller passed and the walk
//! has not seen is written (`%v = load iW, ptr A, align 1`, `A` the
//! parameter or a new `%fx.<k> = getelementptr inbounds nuw i8, ptr %p, IX
//! off`); any other load is the bytes' value. At the `ret`, before it, the
//! final stores (`fixed_mem::finals`).
//!
//! **Branches on data.** `br i1 %c` on a value of the text writes the
//! branch; each arm is walked to the branch block's immediate
//! post-dominator `J` (an arm that leaves for an outer arm's join or
//! returns is refused), which ends with `br label %J'`; `J'` (a block
//! label is `u<k>.<label>` on its `k`-th block written, from 0) starts with
//! a `phi` per `phi` of `J` whose arms differ, then a `phi i8` per byte
//! whose arms differ (`fixed_mem::merge`). New names are `fx.<k>`, `k` from
//! 0 in the order made; a function that has a name `fx.*` or `u<digits>.*`
//! (a value, a parameter or a label), or a quoted name, is refused.

use crate::fixed_mem::{Array, Out};
use crate::fixed_val::{Val, width};
use crate::parse::{group, parts};
use crate::target::Target;

/// A block of the function: its label and its instructions (line, text).
pub(crate) type Blk = (String, Vec<(usize, String)>);

/// The parameters: the arrays and the integers' values by name.
type Params = (Vec<Array>, Vec<(String, Val)>);

/// Numbered lines.
type Lines = Vec<(usize, String)>;

/// The most blocks the walk runs.
pub(crate) const MAX_VISITS: usize = 4_096;

/// Does the pass take the function of `head` and body `blocks` (module
/// doc)?
fn taken(head: &str, blocks: &[Blk]) -> bool {
    let lines = || blocks.iter().flat_map(|b| &b.1).map(|(_, t)| t.as_str());
    let flag = |t: &str| t.starts_with("br i1 true,") || t.starts_with("br i1 false,");
    let undef = |t: &str| {
        t.contains(" = select ") && t.split_whitespace().any(|w| w == "undef" || w == "undef,")
    };
    let null = |w: &str| w == "null" || w == "null,";
    if lines().any(|t| t.split_whitespace().any(null) || undef(t) || flag(t)) {
        return true;
    }
    if local_loop(blocks) {
        return true;
    }
    let at = |l: &str| blocks.iter().position(|b| b.0 == l);
    let back = blocks.iter().enumerate().any(|(i, b)| {
        b.1.last()
            .is_some_and(|(_, t)| targets(t).iter().any(|l| at(l).is_none_or(|j| j <= i)))
    });
    // a pointer at a constant offset of a pointer parameter: the
    // parameter, or `getelementptr` of one by a literal index
    let mut fixed: Vec<String> = ptr_params(head);
    for t in lines() {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let ws: Vec<&str> = rhs.split_whitespace().collect();
        let (Some(base), Some(ix)) = (ws.iter().position(|w| *w == "ptr"), ws.last()) else {
            continue;
        };
        let base = ws.get(base + 1).map_or("", |b| b.trim_end_matches(','));
        let literal = ix.parse::<i64>().is_ok();
        if ws[0] == "getelementptr" && literal && fixed.iter().any(|f| base == format!("%{f}")) {
            fixed.push(d.trim_start_matches('%').to_string());
        }
    }
    let constant_store = |t: &str| {
        let ws: Vec<&str> = t.split_whitespace().collect();
        ws.first() == Some(&"store")
            && ws.get(4).is_some_and(|p| {
                fixed
                    .iter()
                    .any(|f| p.trim_end_matches(',') == format!("%{f}"))
            })
    };
    !back
        && (has_tagged_sret(head)
            || reads_sret(head, blocks)
            || blocks.iter().any(|b| {
                b.1.last().is_some_and(|(_, t)| t.starts_with("br "))
                    && b.1.iter().any(|(_, t)| constant_store(t))
            }))
}

/// Does `blocks` load from an `sret([N x i8])` parameter (or a constant-offset
/// GEP of it), as `x25519::clamp_scalar` does after `llvm.memcpy`?
fn reads_sret(head: &str, blocks: &[Blk]) -> bool {
    let Some(slot) = sret_param(head) else {
        return false;
    };
    let mut ptrs = vec![slot];
    let lines = blocks.iter().flat_map(|b| &b.1).map(|(_, t)| t.as_str());
    for t in lines {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let ws: Vec<&str> = rhs.split_whitespace().collect();
        if ws.first() == Some(&"getelementptr")
            && let (Some(base), Some(ix)) = (
                ws.iter()
                    .position(|w| *w == "ptr")
                    .and_then(|i| ws.get(i + 1))
                    .map(|b| b.trim_end_matches(',')),
                ws.last(),
            )
            && ix.parse::<i64>().is_ok()
            && ptrs.iter().any(|p| p == base)
        {
            ptrs.push(d.trim().to_string());
        } else if ws.first() == Some(&"load")
            && ws
                .get(3)
                .map(|p| p.trim_end_matches(','))
                .is_some_and(|p| ptrs.iter().any(|s| s == p))
        {
            return true;
        }
    }
    false
}

fn sret_param(head: &str) -> Option<String> {
    let at = head.find('@')?;
    let open = at + head[at..].find('(')?;
    let (ps, _) = group(head, open)?;
    parts(ps).into_iter().find_map(|p| {
        let ws: Vec<&str> = p.split_whitespace().collect();
        (ws.first() == Some(&"ptr") && p.contains(" sret(["))
            .then(|| {
                ws.last()
                    .filter(|n| n.starts_with('%'))
                    .map(ToString::to_string)
            })
            .flatten()
    })
}

/// Does `blocks` have a local `alloca [N x i8]` paired with either a
/// `llvm.memset` on a derived `getelementptr` into it or a constant-global
/// `getelementptr` alongside a self-loop whose back-edge is on the false arm?
fn local_loop(blocks: &[Blk]) -> bool {
    let lines = || blocks.iter().flat_map(|b| &b.1).map(|(_, t)| t.as_str());
    let mut allocas = Vec::new();
    let mut geps = Vec::new();
    let mut global_gep = false;
    for t in lines() {
        let Some((d, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let ws: Vec<&str> = rhs.split_whitespace().collect();
        if rhs.starts_with("alloca [") && rhs.contains(" x i8]") {
            allocas.push(d.trim().to_string());
        } else if ws.first() == Some(&"getelementptr")
            && let Some(p) = ws
                .iter()
                .position(|w| *w == "ptr")
                .and_then(|i| ws.get(i + 1))
                .map(|b| b.trim_end_matches(','))
        {
            if p.starts_with('@') {
                global_gep = true;
            } else if allocas.iter().chain(&geps).any(|a| a == p) {
                geps.push(d.trim().to_string());
            }
        }
    }
    if allocas.is_empty() {
        return false;
    }
    let memset_gep = lines().any(|t| {
        t.contains("@llvm.memset.p0.")
            && t.find('(')
                .and_then(|o| group(t, o))
                .and_then(|(a, _)| parts(a).into_iter().next())
                .and_then(|p| p.split_whitespace().last())
                .is_some_and(|p| geps.iter().any(|g| g == p))
    });
    let false_self = blocks.iter().any(|(lbl, ins)| {
        ins.last()
            .filter(|(_, t)| t.starts_with("br i1 "))
            .is_some_and(|(_, t)| {
                let ts = targets(t);
                ts.len() == 2 && ts[1] == *lbl && ts[0] != *lbl
            })
    });
    let local_i128 = lines().any(|t| {
        let ws: Vec<&str> = t.split_whitespace().collect();
        ws.first() == Some(&"store")
            && ws.get(1) == Some(&"i128")
            && ws
                .get(4)
                .map(|p| p.trim_end_matches(','))
                .is_some_and(|p| allocas.iter().chain(&geps).any(|a| a == p))
    });
    memset_gep || (global_gep && false_self) || local_i128
}

/// The labels terminator `t` branches to.
pub(crate) fn targets(t: &str) -> Vec<String> {
    let ws: Vec<&str> = t.split_whitespace().collect();
    ws.windows(2)
        .filter(|p| p[0] == "label")
        .map(|p| {
            p[1].trim_end_matches(',')
                .trim_start_matches('%')
                .to_string()
        })
        .collect()
}

/// The blocks of `lines` (after the `define` line, to its `}`); `None`
/// when a line's tail is not attachments or an instruction comes before
/// the entry block's label (the walk does not take such a function).
fn blocks(lines: &[(usize, String)]) -> Option<Vec<Blk>> {
    let mut out: Vec<Blk> = Vec::new();
    for (n, raw) in lines {
        let t = crate::line::text(raw).ok()?;
        if t.trim().is_empty() || t.trim().starts_with("#dbg_") {
            continue;
        }
        if t == "}" {
            break;
        }
        match t.strip_suffix(':') {
            Some(l) if !t.starts_with(' ') => out.push((l.to_string(), Vec::new())),
            _ => out.last_mut()?.1.push((*n, t.trim().to_string())),
        }
    }
    Some(out)
}

/// A name the walk makes (`fx.*`, `u<digits>.*`) that `name` already is.
fn reserved(name: &str) -> bool {
    let copy = name
        .strip_prefix('u')
        .and_then(|r| r.split_once('.'))
        .is_some_and(|(d, _)| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
    name.starts_with("fx.") || copy
}

/// Optional `initializes((lo, hi))` range on parameter `p`, validated against `bytes`.
fn init_range(p: &str, bytes: u32) -> Result<Option<(u32, u32)>, String> {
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
    if lo >= hi || hi > bytes {
        return Err(format!(
            "invalid `initializes(({lo}, {hi}))` for {bytes} bytes"
        ));
    }
    Ok(Some((lo, hi)))
}

/// Names of `ptr ... dereferenceable(N) ... %name` parameters of `head`,
/// independent of `initializes` range validation so `rewrite` surfaces bad
/// `initializes` ranges instead of silently skipping the walk.
fn ptr_params(head: &str) -> Vec<String> {
    let Some(at) = head.find('@') else {
        return Vec::new();
    };
    let Some(open) = head[at..].find('(').map(|o| at + o) else {
        return Vec::new();
    };
    let Some((ps, _)) = group(head, open) else {
        return Vec::new();
    };
    parts(ps)
        .into_iter()
        .filter_map(|p| {
            let ws: Vec<&str> = p.split_whitespace().collect();
            let has_deref = ws.iter().any(|w| {
                w.strip_prefix("dereferenceable(")
                    .and_then(|r| r.strip_suffix(')'))
                    .and_then(|n| n.parse::<u32>().ok())
                    .is_some()
            });
            (ws.first() == Some(&"ptr") && has_deref)
                .then(|| {
                    ws.last()
                        .and_then(|n| n.strip_prefix('%'))
                        .map(str::to_string)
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
    let Some((ps, _)) = group(head, open) else {
        return false;
    };
    parts(ps).into_iter().any(|p| {
        let ws: Vec<&str> = p.split_whitespace().collect();
        let bytes = ws.iter().find_map(|w| {
            w.strip_prefix("dereferenceable(")?
                .strip_suffix(')')?
                .parse::<u32>()
                .ok()
        });
        ws.first() == Some(&"ptr")
            && ws.contains(&"writeonly")
            && p.contains(" sret([")
            && bytes.is_some_and(|b| 1 < b && init_range(p, b).ok().flatten() == Some((0, 1)))
    })
}

/// The parameters of `head`: the arrays (`ptr ... dereferenceable(N)`)
/// and the integers (`iW ... %x`) as values.
fn params(head: &str) -> Result<Params, String> {
    let at = head.find('@').ok_or("no symbol")?;
    let open = at + head[at..].find('(').ok_or("no parameters")?;
    let (ps, _) = group(head, open).ok_or("no parameters")?;
    let (mut arrays, mut ints) = (Vec::new(), Vec::new());
    for p in parts(ps).into_iter().filter(|p| !p.is_empty()) {
        let ws: Vec<&str> = p.split_whitespace().collect();
        let name = ws
            .last()
            .and_then(|n| n.strip_prefix('%'))
            .ok_or("a parameter with no name")?;
        let deref = ws.iter().find_map(|w| {
            w.strip_prefix("dereferenceable(")?
                .strip_suffix(')')?
                .parse::<u32>()
                .ok()
        });
        match (ws[0], deref) {
            ("ptr", Some(bytes)) => {
                let writeonly = ws.contains(&"writeonly");
                let init = init_range(p, bytes)?;
                let tagged =
                    writeonly && p.contains(" sret([") && init == Some((0, 1)) && 1 < bytes;
                arrays.push(Array {
                    name: name.to_string(),
                    bytes,
                    local: false,
                    readonly: ws.contains(&"readonly"),
                    writeonly,
                    tagged,
                    widths: Default::default(),
                });
            }
            ("ptr", None) => {
                return Err(format!(
                    "a pointer parameter `%{name}` with no `dereferenceable` size"
                ));
            }
            ("i128", _) => {
                ints.push((name.to_string(), Val::Data(format!("%{name}"), 128)));
            }
            (t, _) => {
                let w = width(t).ok_or_else(|| format!("a parameter of type `{t}`"))?;
                ints.push((name.to_string(), Val::Data(format!("%{name}"), w)));
            }
        }
    }
    Ok((arrays, ints))
}

/// Each block's immediate post-dominator (`None`: none but the exit).
fn post_dominators(bs: &[Blk]) -> Vec<Option<usize>> {
    let n = bs.len();
    let words = n.div_ceil(64);
    let at: std::collections::HashMap<&str, usize> = bs
        .iter()
        .enumerate()
        .map(|(i, b)| (b.0.as_str(), i))
        .collect();
    let succ: Vec<Vec<usize>> = bs
        .iter()
        .map(|b| {
            b.1.last().map_or(Vec::new(), |(_, t)| {
                targets(t)
                    .iter()
                    .filter_map(|l| at.get(l.as_str()).copied())
                    .collect()
            })
        })
        .collect();
    let exit: Vec<bool> = bs
        .iter()
        .map(|b| b.1.last().is_some_and(|(_, t)| t.starts_with("ret")))
        .collect();
    let mut full = vec![!0u64; words];
    if let Some(last) = full.last_mut()
        && !n.is_multiple_of(64)
    {
        *last = (1u64 << (n % 64)) - 1;
    }
    let mut pd: Vec<Vec<u64>> = (0..n)
        .map(|b| {
            if exit[b] {
                let mut row = vec![0u64; words];
                row[b / 64] |= 1u64 << (b % 64);
                row
            } else {
                full.clone()
            }
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev().filter(|&b| !exit[b] && !succ[b].is_empty()) {
            for w in 0..words {
                let mut acc = !0u64;
                for &s in &succ[b] {
                    acc &= pd[s][w];
                }
                if w == b / 64 {
                    acc |= 1u64 << (b % 64);
                }
                if acc != pd[b][w] {
                    pd[b][w] = acc;
                    changed = true;
                }
            }
        }
    }
    let sizes: Vec<usize> = pd
        .iter()
        .map(|row| row.iter().map(|w| w.count_ones() as usize).sum())
        .collect();
    (0..n)
        .map(|b| {
            (0..n)
                .filter(|&d| d != b && (pd[b][d / 64] & (1u64 << (d % 64))) != 0 && sizes[d] < n)
                .max_by_key(|&d| sizes[d])
        })
        .collect()
}

/// The function's lines after its `define` line `head`, rewritten by the
/// walk when it takes the function (module doc), numbered from the first
/// line's number; `Ok(None)` when it does not take it.
pub(crate) fn rewrite(
    ir: &str,
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Lines>, (usize, String)> {
    let first = lines.first().map_or(0, |l| l.0);
    if crate::tag_join::nested(head, lines) {
        return Ok(None);
    }
    let Some(bs) = blocks(lines).filter(|bs| !bs.is_empty() && taken(head, bs)) else {
        return Ok(None);
    };
    if let Some((n, _)) = bs.iter().flat_map(|b| &b.1).find(|(_, t)| t.contains('"')) {
        return Err((
            *n,
            "a quoted name or string in a function the walk takes".into(),
        ));
    }
    let made = |x: &str| format!("a name `%{x}` the walk would make");
    for (n, t) in bs.iter().flat_map(|b| &b.1) {
        if let Some(x) = crate::trip_fold::locals(t)
            .into_iter()
            .find(|x| reserved(&x.2))
        {
            return Err((*n, made(&x.2)));
        }
    }
    let heads = crate::trip_fold::locals(head).into_iter().map(|x| x.2);
    if let Some(x) = bs
        .iter()
        .map(|b| b.0.clone())
        .chain(heads)
        .find(|x| reserved(x))
    {
        return Err((first, made(&x)));
    }
    let bs = crate::fixed_outline::outline(ir, head, bs);
    let (arrays, ints) = params(head).map_err(|e| (first, e))?;
    let out = Out::new(target.index());
    let mut w = crate::fixed_walk::Walk::new(ir, &bs, post_dominators(&bs), arrays, out);
    w.run(ints)?;
    let mut text = Vec::new();
    for (label, ls) in &w.out.blocks {
        text.push(format!("{label}:"));
        text.extend(ls.iter().map(|(_, l)| l.clone()));
    }
    text.push("}".to_string());
    Ok(Some((first..).zip(text).collect()))
}

/// The text of function `@symbol` of module `ir` after the inliner and the
/// walk, one line each, the `define` line first (`None`: the walk does not
/// take it); `Err` at the line refused. recant-smt's walk writes the same
/// text (the parity test).
pub fn walked(ir: &str, symbol: &str) -> Result<Option<Vec<String>>, (usize, String)> {
    let target = crate::gate_text::gate(ir)?.target();
    let lines = crate::inline::inlined(ir, symbol)?;
    let at = ir.lines().position(|l| l == lines[0]).unwrap_or(0);
    let numbered: Vec<(usize, String)> = (at + 2..).zip(lines[1..].iter().cloned()).collect();
    let walked = rewrite(ir, &lines[0], &numbered, target)?;
    Ok(walked.map(|w| {
        std::iter::once(lines[0].clone())
            .chain(w.into_iter().map(|(_, l)| l))
            .collect()
    }))
}

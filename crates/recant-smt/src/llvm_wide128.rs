//! Four-word `i128` values (#964) in the checker's independent LLVM
//! reading, written apart from `recant_lift::wide128`.
//!
//! Without slice capacities, when the 32-bit, the low-word and the
//! two-word `i64` readings all refuse a function, it is read with each
//! `i128` value `%v` as four 32-bit words `%v.w0` (bits 0 to 31) to
//! `%v.w3` (bits 96 to 127). The gate takes three `i128` lines only
//! (`crate::llvm_gate_wide128`, the lines of `poly1305::clamp_r`): `%v =
//! load i128, ptr %p, align N`, `%v = and i128 %a, C` with a constant
//! `C`, and `store i128 %v, ptr %p, align N`; #1011 adds `lshr i128` by a
//! constant (`crate::llvm_wide128_shift`), and `trunc` to `i64` and an
//! `i128 noundef` parameter beside two-word `i64` values
//! (`crate::llvm_wide128_two`); #1017 adds `poly1305::mac`'s tag, a
//! `zext` of an `i64`, a `shl` by a constant, an `or` and an `add`
//! (`crate::llvm_wide128_arith`, after the local arrays' rewrite). No
//! other line defines or reads an `i128` value (a shift by a value or by
//! 128 or more, `ashr`, `sub`, `mul`, an `add` with flags, another cast,
//! an `icmp`, a `phi` or a return of `i128` is refused there).
//! Each such line, after the gate and the inliner, becomes its [`Group`]
//! of 32-bit lines of the same line number, which the 32-bit reading then
//! reads as it reads any other:
//!
//! - a load: `%v.wj = load i32, ptr P, align M`, `P` the pointer `%p`
//!   (word 0) or `%v.wj.at = getelementptr inbounds nuw i8, ptr %p, iP
//!   4j`, `M` the lesser of `N` and 4;
//! - an `and`: `%v.wj = and i32 %a.wj, Cj`, `Cj` bits `32j` to `32j + 31`
//!   of `C`;
//! - a store: `store i32 %v.wj, ptr P, align M`, its pointers `%v.wj.to`.
//!
//! Each group is a lemma against its 128-bit reading
//! (`crate::lift_wide128`): its four words are the value's four words, or
//! its four stores write the bytes the 128-bit store writes.

use crate::llvm_target::Target;

/// The start of each refusal of the four-word form.
pub const REFUSED: &str = "read as four-word `i128` values: ";

/// What a group's 128-bit line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// `%v = load i128, ptr %p`.
    Load,
    /// `%v = and i128 %a, C`.
    And(u128),
    /// `store i128 %v, ptr %p`.
    Store,
    /// `%v = lshr i128 %a, K` (#1011, `crate::llvm_wide128_shift`).
    Lshr(u32),
    /// `%v = ashr i128 %a, K` (#1193, `crate::llvm_wide128_shift`).
    Ashr(u32),
    /// `%v = lshr i128 %a, %b` by a `zext i32` value `%b` (`crate::llvm_wide128_shift`).
    LshrVar(String),
    /// `%v = ashr i128 %a, %b` by a `zext i32` value `%b` (`crate::llvm_wide128_shift`).
    AshrVar(String),
    /// `%v = trunc i128 %a to i64` (#1011, `crate::llvm_wide128_two`).
    Trunc,
    /// `%v = trunc i128 %a to i32` (#1193, `crate::llvm_wide128_two`).
    Trunc32,
    /// A parameter `i128 noundef %v` (#1011, `crate::llvm_wide128_two`).
    Param,
    /// `%v = zext i64 %a to i128` (#1017, `crate::llvm_wide128_arith`).
    Zext,
    /// `%v = sext i64 %a to i128` (`crate::llvm_wide128_arith`).
    Sext,
    /// `%v = sext i32 %a to i128` (#1193, `crate::llvm_wide128_arith`).
    Sext32,
    /// `%v = mul [nuw] [nsw] i128 %a, C` (`crate::llvm_wide128_mul`).
    Mul(u128),
    /// `%v = mul [nuw] [nsw] i128 %a, %b`, second operand `%b` (`sext i32`, #1193).
    MulPair(String),
    /// `%v = mul [nuw] [nsw] i128 %a, %b`, second operand `%b` (`zext i64`, #1201).
    MulU64Pair(String),
    /// `%v = shl i128 %a, K` (#1017).
    Shl(u32),
    /// `%v = or i128 %a, %b`, the second operand `%b` (#1017).
    Or(String),
    /// `%v = add i128 %a, %b`, the second operand `%b` (#1017).
    Add(String),
    /// `%v = add [nuw] [nsw] i128 %a, C` (#1193).
    AddConst(u128),
    /// `%v = icmp ult i128 %a, C` (#1193).
    IcmpUlt(u128),
    /// `%v = sub [nuw] [nsw] i128 %a, %b`, the second operand `%b`
    /// (#1211, `crate::llvm_wide128_arith`).
    Sub(String),
    /// `%v = icmp [samesign] PRED i128 %a, B` (#1211,
    /// `crate::llvm_wide128_cmp`): `PRED` `eq`, `ult` or `ugt`, and `B`
    /// (a constant's words also in the words' `c`).
    Icmp(String, Wide),
    /// `%v = select i1 %c, i128 A, i128 B` (#1211): the condition and the
    /// arms (a constant's words also in the words' `off` (A) and `c` (B)).
    Select(String, Wide, Wide),
    /// `%v = zext [nneg] i32 %a to i128` (#1211).
    Zext32,
    /// `%v = zext i1 %a to i128` (#1211).
    Zext1,
    /// `%v = mul [nuw] [nsw] i128 %a, %b` of any two values, the second
    /// operand `%b` (#1211, `crate::llvm_wide128_mul`).
    MulGen(String),
    /// `%v = sub [nuw] [nsw] i128 C, %b` of a constant `C` (#1224,
    /// `crate::llvm_wide128_arith`): the operand is `%b`.
    SubFrom(u128),
    /// `%v = sdiv i128 %n, %d` by a `zext i32` value `%d` (#1224,
    /// `crate::llvm_wide128_div`).
    Sdiv(String),
    /// `%v = sdiv i128 %n, %d` by any local `%d` (#1730,
    /// `crate::llvm_wide128_div`).
    SdivGen(String),
    /// `%v = freeze i128 %a` (#1730, `crate::llvm_wide128_arith`).
    Freeze,
    /// `%v = tail call i128 @llvm.abs.i128(i128 %a, i1 false)` (#1730,
    /// `crate::llvm_wide128_arith`).
    Abs,
}

/// An `i128` operand of a compare or a select (#1211): a local's name, or
/// a constant, or `undef` (#1730: true arm of `select` only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wide {
    /// `%b`.
    Local(String),
    /// A constant.
    Const(u128),
    /// `undef`.
    Undef,
}

/// One of a group's 32-bit lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// The word it defines (a load, an `and`) or stores (a store).
    pub name: String,
    /// An `and`'s, an `lshr`'s or a `trunc`'s operand word; the pointer of
    /// a load or store.
    pub from: String,
    /// A load's or store's byte offset from `%p`; an `lshr` word's shift
    /// right of `from` (32: the word is 0).
    pub off: u32,
    /// An `and`'s constant; an `lshr` word's shift left of the operand's
    /// next word after `from` (0: none).
    pub c: u32,
}

/// A 128-bit line and the 32-bit lines that stand for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// What the 128-bit line does.
    pub op: Op,
    /// The value it defines or stores.
    pub value: String,
    /// An `and`'s operand; the pointer `%p` of a load or store.
    pub operand: String,
    /// Its 32-bit lines, in order.
    pub words: Vec<Word>,
}

/// The group of the gated `i128` line of production `p` and token texts
/// `t`, or `None` for any other line.
fn group(p: &str, t: &[&str]) -> Option<Group> {
    let words = |v: &str, ptr: &str, tag: &str| {
        (0..4u32)
            .map(|j| Word {
                name: format!("{v}.w{j}"),
                from: match j {
                    0 => ptr.to_string(),
                    _ => format!("{v}.w{j}.{tag}"),
                },
                off: 4 * j,
                c: 0,
            })
            .collect()
    };
    let name = |s: &str| s.strip_prefix('%').map(str::to_string);
    let (op, value, operand, words) = match (p, t) {
        ("load", [v, "=", "load", "i128", ",", "ptr", ptr, ",", "align", _]) => {
            let (v, ptr) = (name(v)?, name(ptr)?);
            (Op::Load, v.clone(), ptr.clone(), words(&v, &ptr, "at"))
        }
        ("store", ["store", "i128", v, ",", "ptr", ptr, ",", "align", _]) => {
            let (v, ptr) = (name(v)?, name(ptr)?);
            (Op::Store, v.clone(), ptr.clone(), words(&v, &ptr, "to"))
        }
        ("binary", [v, "=", "lshr", "i128", a, ",", k]) => {
            return crate::llvm_wide128_shift::group(name(v)?, name(a)?, k.parse().ok()?);
        }
        ("binary", [v, "=", "ashr", "i128", a, ",", k]) => {
            return crate::llvm_wide128_shift::ashr_group(name(v)?, name(a)?, k.parse().ok()?);
        }
        ("cast", [v, "=", "trunc", .., "i128", a, "to", "i64"]) => {
            return Some(crate::llvm_wide128_two::trunc(name(v)?, name(a)?));
        }
        ("cast", [v, "=", "trunc", .., "i128", a, "to", "i32"]) => {
            return Some(crate::llvm_wide128_two::trunc32(name(v)?, name(a)?));
        }
        ("binary", [v, "=", "and", "i128", a, ",", c]) => {
            let (v, a, c) = (name(v)?, name(a)?, c.parse::<i128>().ok()? as u128);
            let ws = (0..4u32)
                .map(|j| Word {
                    name: format!("{v}.w{j}"),
                    from: format!("{a}.w{j}"),
                    off: 0,
                    c: (c >> (32 * j)) as u32,
                })
                .collect();
            (Op::And(c), v, a, ws)
        }
        _ => return None,
    };
    Some(Group {
        op,
        value,
        operand,
        words,
    })
}

/// The 32-bit lines of group `g` at alignment `align` in a module of
/// `target`.
fn lines(g: &Group, align: u64, target: Target) -> Vec<String> {
    match &g.op {
        Op::Lshr(_) => return crate::llvm_wide128_shift::lines(g),
        Op::Ashr(_) => return crate::llvm_wide128_shift::ashr_lines(g),
        Op::LshrVar(_) | Op::AshrVar(_) => return crate::llvm_wide128_shift::var_lines(g),
        Op::Trunc | Op::Trunc32 | Op::Param => return crate::llvm_wide128_two::lines(g),
        Op::Zext
        | Op::Sext
        | Op::Sext32
        | Op::Shl(_)
        | Op::Or(_)
        | Op::Add(_)
        | Op::AddConst(_)
        | Op::IcmpUlt(_)
        | Op::Sub(_)
        | Op::Icmp(..)
        | Op::Select(..)
        | Op::Zext32
        | Op::Zext1
        | Op::MulGen(_)
        | Op::SubFrom(_)
        | Op::Sdiv(_)
        | Op::SdivGen(_)
        | Op::Freeze
        | Op::Abs => {
            return crate::llvm_wide128_arith::lines(g);
        }
        Op::Mul(c) => return crate::llvm_wide128_mul::lines(g, *c),
        Op::MulPair(b) => return crate::llvm_wide128_mul::lines_pair(g, b),
        Op::MulU64Pair(b) => return crate::llvm_wide128_mul::lines_u64_pair(g, b),
        Op::Load | Op::Store | Op::And(_) => {}
    }
    let mut out = Vec::new();
    for w in &g.words {
        if w.off > 0 {
            out.push(format!(
                "  %{} = getelementptr inbounds nuw i8, ptr %{}, {} {}",
                w.from,
                g.operand,
                target.usize_type(),
                w.off
            ));
        }
        out.push(match g.op {
            Op::Load => format!(
                "  %{} = load i32, ptr %{}, align {}",
                w.name,
                w.from,
                align.min(4)
            ),
            Op::Store => format!(
                "  store i32 %{}, ptr %{}, align {}",
                w.name,
                w.from,
                if w.off == 0 {
                    align.min(8)
                } else {
                    align.min(4)
                }
            ),
            _ => format!("  %{} = and i32 %{}, {}", w.name, w.from, w.c as i32),
        });
    }
    out
}

/// The values group `g`'s 32-bit lines define (a load's or store's
/// pointers and words included), in line order.
pub(crate) fn names(g: &Group) -> Vec<String> {
    lines(g, 4, Target::Riscv32)
        .iter()
        .filter_map(|l| l.trim_start().strip_prefix('%')?.split_once(" = "))
        .map(|(n, _)| n.to_string())
        .collect()
}

/// Lines with their (1-based) line numbers.
type Numbered = Vec<(usize, String)>;

/// The lines `numbered` of a function of `target` (after the gate and the
/// inliner), each `i128` line as its group's 32-bit lines of the same
/// number, and the groups; `Err` when no line is of `i128`.
pub(crate) fn lanes(
    numbered: &[(usize, String)],
    target: Target,
) -> Result<(Numbered, Vec<Group>), String> {
    let (mut out, mut groups) = (Vec::with_capacity(numbered.len()), Vec::new());
    for (n, raw) in numbered {
        let read = crate::llvm_tail::text(raw)
            .and_then(|t| crate::llvm_gate::gate(t, target))
            .ok()
            .and_then(|(p, toks)| {
                let t: Vec<&str> = toks.iter().map(|x| x.0.as_str()).collect();
                let align = t.last()?.parse::<u64>().ok().unwrap_or(1);
                group(p, &t).map(|g| (g, align))
            });
        match read {
            Some((g, align)) => {
                out.extend(lines(&g, align, target).into_iter().map(|l| (*n, l)));
                groups.push(g);
            }
            None => out.push((*n, raw.clone())),
        }
    }
    if groups.is_empty() {
        return Err(format!("{REFUSED}no `i128` value"));
    }
    Ok((out, groups))
}

/// Read function `@symbol` of the gated IR `gated` as four-word `i128`
/// values: the 32-bit function, or why the form does not hold.
pub fn read_gated(
    gated: &crate::llvm_ir::Gated<'_>,
    symbol: &str,
) -> Result<crate::llvm_ir::Func, String> {
    crate::llvm_ir::read_at_gated(gated, symbol, &[], (false, true))
        .or_else(|_| crate::llvm_wide128_two::read_gated(gated, symbol, &[]))
}

/// The groups of function `@symbol` of `ir` read as four-word `i128`
/// values, in line order.
pub fn groups(ir: &str, symbol: &str) -> Result<Vec<Group>, String> {
    let target = crate::llvm_ir::gate(ir)?.target();
    let text = crate::llvm_inline::inlined(ir, symbol)?;
    let params = crate::llvm_wide128_two::head(&text[0]).map(|(_, p)| p);
    let numbered: Vec<(usize, String)> = (1..).zip(text.into_iter().skip(1)).collect();
    let (_, groups) = lanes(&numbered, target)?;
    Ok(params.into_iter().flatten().chain(groups).collect())
}

//! The checker's gate of the module lines a function depends on (#509),
//! written apart from the lifter's (`recant_lift::gate_module`). Trusted
//! code. After the module's text passed its rules (`crate::llvm_gate_text`:
//! bytes, strings, line kinds, one data layout, one definition per name),
//! each module line a gated function depends on must be a production of
//! [`MODULE`] whole, printed as LLVM prints it ([`check`]): the definition
//! of each global a `getelementptr` or a copy reads, the `declare` of each
//! function a panic calls, and each attribute group that `declare` names.

use crate::llvm_gate::{Production, lit, matched, nat, one, opt, pow2, whole};
use crate::llvm_lex::Token;

/// The module productions.
pub(crate) const MODULE: [Production; 4] = [
    ("global", false, global),
    ("declare", false, declare),
    ("attributes", false, attributes),
    ("datalayout", false, datalayout),
];

/// The count of bytes string text `s` prints, when it is LLVM's printing
/// of them: ` ` to `~` itself but `"` and `\`, `\` as `\\`, any other
/// byte `\XX` in upper-case hex.
fn string_bytes(s: &str) -> Option<usize> {
    let plain = |b: u8| (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\';
    let mut it = s.bytes();
    let mut n = 0;
    while let Some(b) = it.next() {
        if b == b'\\' {
            let h = it.next()?;
            if h == b'\\' {
                n += 1;
                continue;
            }
            let l = it.next()?;
            let digit = |d: u8| match d {
                b'0'..=b'9' => Some(d - b'0'),
                b'A'..=b'F' => Some(d - b'A' + 10),
                _ => None,
            };
            let v = digit(h)? * 16 + digit(l)?;
            if plain(v) || v == b'\\' {
                return None;
            }
        } else if !plain(b) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// `@g = private unnamed_addr|local_unnamed_addr constant [N x i8]
/// c"...", align N`, the string `N` bytes as LLVM prints them.
fn global(t: &[&str]) -> bool {
    let read = || {
        let t = lit(one(t, crate::llvm_gate::global)?, "=")?;
        let t = lit(t, "private unnamed_addr").or_else(|| lit(t, "local_unnamed_addr"))?;
        let t = lit(t, "constant [")?;
        let (n, t) = t.split_first()?;
        nat(n).then_some(())?;
        let (s, t) = lit(t, "x i8 ] c")?.split_first()?;
        let text = s.strip_prefix('"')?.strip_suffix('"')?;
        (string_bytes(text)? == n.parse::<usize>().ok()?).then_some(())?;
        one(lit(t, ", align")?, pow2)
    };
    whole(read())
}

/// A `declare` parameter (a panic argument with no value).
fn declared<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    if let Some(rest) = lit(t, "i64 noundef").or_else(|| lit(t, "ptr noundef nonnull")) {
        return Some(rest);
    }
    let t = lit(
        opt(lit(t, "ptr noalias nofree noundef")?, "nonnull"),
        "readonly",
    )?;
    let t = lit(t, "align").and_then(|r| one(r, pow2)).unwrap_or(t);
    let t = lit(t, "captures ( address , read_provenance )")?;
    Some(
        lit(t, "dereferenceable (")
            .and_then(|r| lit(one(r, nat)?, ")"))
            .unwrap_or(t),
    )
}

/// `declare void @f(P, ...) unnamed_addr #N`.
fn declare(t: &[&str]) -> bool {
    let read = || {
        let mut t = lit(one(lit(t, "declare void")?, crate::llvm_gate::global)?, "(")?;
        if let Some(rest) = lit(t, ")") {
            t = rest;
        } else {
            t = declared(t)?;
            while let Some(rest) = lit(t, ",") {
                t = declared(rest)?;
            }
            t = lit(t, ")")?;
        }
        one(lit(t, "unnamed_addr")?, crate::llvm_gate::group)
    };
    whole(read())
}

/// An attribute group's words and string attributes, in LLVM's order.
const GROUP: [&str; 9] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "nonlazybind",
    "optsize",
    "uwtable",
    "\"probe-stack\" = \"inline-asm\"",
    "\"target-cpu\" = \"x86-64\"",
];

/// `attributes #N = { words "k"="v" ... }`.
fn attributes(t: &[&str]) -> bool {
    let read = || {
        let t = lit(one(lit(t, "attributes")?, crate::llvm_gate::group)?, "= {")?;
        lit(GROUP.iter().fold(t, |t, g| opt(t, g)), "}")
    };
    whole(read())
}

/// rustc's x86-64 data layout (little-endian), its quotes included.
pub(crate) const DATALAYOUT: &str =
    "\"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";

/// `target datalayout = "..."`.
fn datalayout(t: &[&str]) -> bool {
    t == ["target", "datalayout", "=", DATALAYOUT]
}

/// Each module line `pick` takes, as production `want` whole (after the
/// tail parser); else `line N: what: why`.
fn each(lines: &[&str], pick: &dyn Fn(&str) -> bool, want: &str, what: &str) -> Result<(), String> {
    for (k, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
        let found = crate::llvm_tail::text(l).and_then(|t| matched(t, &MODULE));
        match found {
            Ok((p, _)) if p == want => {}
            Ok((p, _)) => {
                return Err(format!(
                    "line {}: {what}: a `{p}` line where a `{want}` line goes",
                    k + 1
                ));
            }
            Err(e) => return Err(format!("line {}: {what}: {e}", k + 1)),
        }
    }
    Ok(())
}

/// The module lines that the gated function lines `read` depend on, each
/// a production (module doc); else the first that is not, and why.
pub(crate) fn check(ir: &str, read: &[(&str, Vec<Token>)]) -> Result<(), String> {
    let named = |n: &&str| {
        n.strip_prefix('@')
            .is_some_and(|g| !g.starts_with("llvm.") && g != "rust_eh_personality")
    };
    let (mut tables, mut callees) = (Vec::new(), Vec::new());
    for (p, toks) in read {
        let mut globals = toks.iter().map(|t| t.0.as_str()).filter(named);
        match *p {
            "getelementptr" | "memcpy" => tables.extend(globals.map(|g| &g[1..])),
            "panic" => callees.extend(globals.next().map(|g| &g[1..])),
            _ => {}
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    for g in &tables {
        let head = format!("@{g} = ");
        let what = format!("the definition of `@{g}`");
        each(&lines, &|l| l.starts_with(&head), "global", &what)?;
    }
    for f in &callees {
        let pick = |l: &str| l.starts_with("declare ") && l.contains(f);
        each(
            &lines,
            &pick,
            "declare",
            &format!("the declaration of `@{f}`"),
        )?;
        for l in lines.iter().filter(|l| pick(l)) {
            let after = l.rsplit(')').next().unwrap_or_default();
            for g in after.split_whitespace().filter(|g| g.starts_with('#')) {
                let group = |a: &str| {
                    a.starts_with("attributes ")
                        && a.match_indices(g).any(|(i, _)| {
                            !a[i + g.len()..].starts_with(|d: char| d.is_ascii_digit())
                        })
                };
                let what = format!("the attribute group `{g}` of `@{f}`");
                each(&lines, &group, "attributes", &what)?;
            }
        }
    }
    Ok(())
}

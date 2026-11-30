//! The checker's inliner (#766), written apart from the lifter's
//! (`recant_lift::inline`). Trusted code: it writes the text
//! [`crate::llvm_ir`] reads when a function calls a function of its
//! module (`crate::llvm_gate_call`), before any reading
//! (`crate::llvm_body`). Both inliners write the same text byte for byte
//! (the parity test), by the same rules:
//!
//! - **Order**: innermost first, call sites in text order. A callee is
//!   inlined whole (its calls first), then replaces its call; then the
//!   caller's next call. Site numbers count the replacements from 0 over
//!   the whole inlining, in the order they are made.
//! - **Callee**: a `define void` of the module, its lines through the gate
//!   whole (`crate::llvm_gate::function`, calls taken); no call cycle, at
//!   most [`DEPTH`] calls deep and [`LINES`] lines in all; no `#dbg_`
//!   record, nothing `crate::llvm_panic_alloca` would drop, no `noreturn`
//!   group; an entry block with a label; one `ret void` and no other
//!   return; each `alloca` in its entry block (called from a later block
//!   of the caller as written, they go to the caller's entry block,
//!   `crate::llvm_inline_hoist`, #1017); arguments the parameters in number and first word
//!   (`ptr`, `i32`, `i64`, `i128`). The callee's attributes do not enter the caller: they
//!   only state facts, and the caller holds fewer.
//! - **Text**: each callee line on its gate tokens, printed as LLVM prints
//!   them (`crate::llvm_gate::llvm_printed`; metadata attachments go):
//!   a parameter is its argument word for word (a local, or an `i32`
//!   literal, #970: whole words, never a part of a name; the gate after
//!   the inliner refuses a literal no production takes), the entry label
//!   the caller's block, any
//!   other name or label `L` is `inl.<site>.L` (a clash with a name of the
//!   caller is refused). The entry block's lines, terminator too, stand in
//!   place of the call. With one block the `ret void` goes. Otherwise the
//!   other blocks follow under their names, and the `ret void` of the
//!   return block is replaced by the caller's lines after the call to its
//!   terminator; then each caller `phi` naming the caller's block names
//!   `inl.<site>.<return label>`. No label is made.

use crate::llvm_target::Target;

/// The deepest chain of inlined calls.
pub const DEPTH: usize = 4;
/// The most lines of an inlined function.
pub const LINES: usize = 16_384;

/// A numbered line (its module line, for a refusal).
type Numbered = (usize, String);

/// A line's production and printed words, when the gate takes it.
fn words(raw: &str, target: Target) -> Option<(&'static str, Vec<String>)> {
    let line = crate::llvm_tail::text(raw).ok()?;
    let (p, toks) = crate::llvm_gate::gate(line, target).ok()?;
    Some((p, toks.into_iter().map(|t| t.0).collect()))
}

fn production(raw: &str, target: Target) -> &'static str {
    words(raw, target).map_or("", |w| w.0)
}

/// The block label line `raw` opens (no `:`), if any.
fn opens(raw: &str, target: Target) -> Option<String> {
    let (p, w) = words(raw, target)?;
    (p == "label").then(|| w[0].trim_end_matches(':').to_string())
}

/// Module `ir` with lines `from..=to` (0-based) replaced by `text`.
fn swapped(ir: &str, (from, to): (usize, usize), text: &[String]) -> String {
    let all: Vec<&str> = ir.lines().collect();
    let kept = all[..from].iter().copied();
    let new = text.iter().map(String::as_str);
    let after = all.get(to + 1..).unwrap_or_default().iter().copied();
    let mut out: String = kept.chain(new).chain(after).collect::<Vec<_>>().join("\n");
    out.push('\n');
    out
}

/// The text read of function `fn_lines` (its `define` line at 0-based line
/// `at` of `ir`, to its `}`): panic setup dropped and the gate with calls
/// taken, every call inlined, then the gate on the inlined text (in `ir`
/// with the function's lines replaced) with no call taken.
pub(crate) fn read(
    ir: &str,
    fn_lines: &[&str],
    at: usize,
    noreturn: &[String],
    target: Target,
) -> Result<Vec<String>, String> {
    let lines: Vec<String> = match crate::llvm_panic_alloca::rewrite(fn_lines, noreturn, target) {
        Some(ls) => ls,
        None => fn_lines.iter().map(|l| l.to_string()).collect(),
    };
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    crate::llvm_gate::function(ir, at + 1, &refs, target, true)?;
    crate::llvm_gate_decl::dropped(ir, at + 1, fn_lines, &lines, target)?;
    if !refs.iter().any(|l| production(l, target) == "call") {
        return Ok(lines);
    }
    let mut run = Run {
        ir,
        target,
        noreturn,
        sites: 0,
    };
    let numbered: Vec<Numbered> = (at + 1..).zip(lines).collect();
    let text: Vec<String> = run
        .whole(numbered, Vec::new())?
        .into_iter()
        .map(|l| l.1)
        .collect();
    let module = swapped(ir, (at, at + fn_lines.len() - 1), &text);
    let refs: Vec<&str> = text.iter().map(String::as_str).collect();
    crate::llvm_gate::function(&module, at + 1, &refs, target, false)?;
    Ok(text)
}

/// The text of `@symbol` in `ir` after the inliner ([`read`]'s), one line
/// each, the `define` line first: the lifter's inliner writes the same.
pub fn inlined(ir: &str, symbol: &str) -> Result<Vec<String>, String> {
    let target = crate::llvm_gate_text::gate(ir)?.target();
    let all: Vec<&str> = ir.lines().collect();
    let head = format!("@{symbol}(");
    let at = all
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(&head));
    let at = at.ok_or(format!("no function @{symbol}"))?;
    let end = all[at..]
        .iter()
        .position(|l| l.starts_with('}'))
        .map_or(at, |e| at + e);
    read(
        ir,
        &all[at..=end],
        at,
        &crate::llvm_panic::noreturn(ir),
        target,
    )
}

struct Run<'a> {
    ir: &'a str,
    target: Target,
    noreturn: &'a [String],
    sites: usize,
}

impl Run<'_> {
    /// `f` with its calls inlined; `chain` the callers above it.
    fn whole(&mut self, mut f: Vec<Numbered>, chain: Vec<String>) -> Result<Vec<Numbered>, String> {
        let t = self.target;
        // whether each call is in the entry block, as written
        let mut entry_calls = Vec::new();
        let mut blocks = 0;
        for (n, l) in &f[1..] {
            if opens(l, t).is_some() {
                blocks += 1;
            } else if production(l, t) == "call" {
                if blocks == 0 {
                    return Err(format!("line {n}: a call in a block with no label"));
                }
                entry_calls.push(blocks == 1);
            }
        }
        for in_entry in entry_calls {
            let Some(k) = f.iter().position(|(_, l)| production(l, t) == "call") else {
                break;
            };
            let n = f[k].0;
            let w = words(&f[k].1, t).map(|w| w.1).unwrap_or_default();
            let sym = w
                .iter()
                .find(|s| s.starts_with('@'))
                .map_or("", |s| &s[1..])
                .to_string();
            if chain.contains(&sym) {
                return Err(format!("line {n}: a recursive call of `@{sym}`"));
            }
            if chain.len() >= DEPTH {
                return Err(format!(
                    "line {n}: a call of `@{sym}` past {DEPTH} calls deep"
                ));
            }
            let callee = self.callee(n, &sym)?;
            let mut deeper = chain.clone();
            deeper.push(sym);
            let callee = self.whole(callee, deeper)?;
            let site = self.sites;
            self.sites += 1;
            f = replace(&f, k, &callee, site, in_entry, t)?;
            if f.len() > LINES {
                return Err(format!("line {n}: an inlined function past {LINES} lines"));
            }
        }
        Ok(f)
    }

    /// Callee `@sym`'s lines (its call on line `n`), gated whole.
    fn callee(&self, n: usize, sym: &str) -> Result<Vec<Numbered>, String> {
        let all: Vec<&str> = self.ir.lines().collect();
        let head = format!("@{sym}(");
        let Some(at) = all
            .iter()
            .position(|l| l.starts_with("define ") && l.contains(&head))
        else {
            return Err(format!(
                "line {n}: the callee `@{sym}` is no function the module defines"
            ));
        };
        let end = all[at..]
            .iter()
            .position(|l| l.starts_with('}'))
            .map_or(at, |e| at + e);
        let lines = &all[at..=end];
        let no = |why: &str| Err(format!("line {n}: the callee `@{sym}`: {why}"));
        if lines.iter().any(|l| l.trim_start().starts_with("#dbg_")) {
            return no("a debug record");
        }
        if crate::llvm_panic_alloca::rewrite(lines, self.noreturn, self.target).is_some() {
            return no("panic-only setup the panic pass would drop");
        }
        crate::llvm_gate::function(self.ir, at + 1, lines, self.target, true)?;
        let def = words(lines[0], self.target)
            .map(|w| w.1)
            .unwrap_or_default();
        if let Some(g) = def.iter().find(|s| crate::llvm_gate::group(s)) {
            let noreturn = all.iter().any(|l| {
                let mut it = l.split_whitespace();
                it.next() == Some("attributes")
                    && it.next() == Some(g.as_str())
                    && it.any(|x| x == "noreturn")
            });
            if noreturn {
                return no("a `noreturn` function");
            }
        }
        let g = def.iter().position(|s| s.starts_with('@')).unwrap_or(0);
        if g == 0 || def[g - 1] != "void" {
            return no("no `void` result");
        }
        Ok((at + 1..)
            .zip(lines.iter().map(|l| l.to_string()))
            .collect())
    }
}

/// The words `w` as `&str`s.
fn refs(w: &[String]) -> Vec<&str> {
    w.iter().map(String::as_str).collect()
}

/// `f` with its call on line `k` replaced by `callee` as site `site`.
fn replace(
    f: &[Numbered],
    k: usize,
    callee: &[Numbered],
    site: usize,
    in_entry: bool,
    t: Target,
) -> Result<Vec<Numbered>, String> {
    let n = f[k].0;
    let no = |why: &str| Err(format!("line {n}: {why}"));
    let call = words(&f[k].1, t).map(|w| w.1).unwrap_or_default();
    let args = crate::llvm_gate_call::arguments(&refs(&call));
    let def = words(&callee[0].1, t).map(|w| w.1).unwrap_or_default();
    let g = def
        .iter()
        .position(|s| s.starts_with('@'))
        .unwrap_or(def.len());
    let params = crate::llvm_gate_call::uses(&refs(&def[g..]));
    let firsts = |v: &[(String, String)]| v.iter().map(|p| p.1.clone()).collect::<Vec<_>>();
    if firsts(&args) != firsts(&params) {
        return no("arguments that are not the callee's parameters in number and type");
    }
    let Some(blk) = f[..k].iter().rev().find_map(|(_, l)| opens(l, t)) else {
        return no("a call in a block with no label");
    };
    let body = &callee[1..callee.len() - 1];
    let Some(entry) = body.first().and_then(|(_, l)| opens(l, t)) else {
        return no("a callee whose entry block has no label");
    };
    // per callee block: (label, lines), and the block of each `ret` and `alloca`
    let mut parts: Vec<(String, Vec<&Numbered>)> = Vec::new();
    let (mut rets, mut ret_block, mut late_alloca, mut any_alloca) = (0, 0, false, false);
    for line in body {
        if let Some(b) = opens(&line.1, t) {
            parts.push((b, Vec::new()));
            continue;
        }
        let at = parts.len() - 1;
        match production(&line.1, t) {
            "ret" => (rets, ret_block) = (rets + 1, at),
            "alloca" => (late_alloca, any_alloca) = (late_alloca || at > 0, true),
            _ => {}
        }
        parts[at].1.push(line);
    }
    if rets != 1 {
        return no(&format!("a callee with {rets} returns, not one `ret void`"));
    }
    if late_alloca {
        return no("a callee `alloca` outside its entry block");
    }
    // called from a later block, the callee's `alloca`s go to the
    // caller's entry block (`crate::llvm_inline_hoist`)
    let lift_allocas = any_alloca && !in_entry;
    let mut moved: Vec<Numbered> = Vec::new();
    let pre = format!("inl.{site}.");
    let taken: std::collections::BTreeSet<String> = f
        .iter()
        .filter_map(|(_, l)| words(l, t))
        .flat_map(|(_, w)| w)
        .filter_map(|w| {
            w.strip_prefix('%')
                .or_else(|| w.strip_suffix(':'))
                .map(str::to_string)
        })
        .collect();
    let to = |w: &String| -> String {
        let Some(v) = w.strip_prefix('%') else {
            return w.clone();
        };
        match params.iter().position(|p| p.0 == *w) {
            Some(i) => args[i].0.clone(),
            None if v == entry => format!("%{blk}"),
            None => format!("%{pre}{v}"),
        }
    };
    let clash = body
        .iter()
        .filter_map(|(_, l)| words(l, t))
        .flat_map(|(_, w)| w)
        .find(|w| {
            w.starts_with('%')
                && to(w)
                    .strip_prefix('%')
                    .is_some_and(|x| x.starts_with(&pre) && taken.contains(x))
        });
    if let Some(w) = clash {
        return no(&format!("an inlined name `{}` the caller has", to(&w)));
    }
    let print = |(m, l): &Numbered| -> Option<Numbered> {
        let (p, w) = words(l, t)?;
        let w: Vec<String> = w.iter().map(to).collect();
        let w: Vec<&str> = w.iter().map(String::as_str).collect();
        (p != "blank").then(|| {
            (
                *m,
                crate::llvm_gate::llvm_printed(true, false, &w, p == "phi"),
            )
        })
    };
    // the caller's lines after the call, to its terminator
    let stop = f[k + 1..]
        .iter()
        .position(|(_, l)| l.starts_with('}') || opens(l, t).is_some());
    let stop = k + 1 + stop.unwrap_or(0);
    let mut mid: Vec<Numbered> = Vec::new();
    for (b, (label, lines)) in parts.iter().enumerate() {
        if b > 0 {
            mid.push((callee[0].0, format!("{pre}{label}:")));
        }
        for line in lines {
            match production(&line.1, t) {
                "ret" => mid.extend(f[k + 1..stop].iter().cloned()),
                "alloca" if lift_allocas => moved.extend(print(line)),
                _ => mid.extend(print(line)),
            }
        }
    }
    let ret_label = format!("%{pre}{}", parts[ret_block].0);
    let from = format!("%{blk}");
    let relabel = |(m, l): &Numbered| -> Numbered {
        match words(l, t) {
            Some(("phi", w)) if ret_block > 0 && w.contains(&from) => {
                let w: Vec<&str> = w
                    .iter()
                    .map(|x| {
                        if *x == from {
                            ret_label.as_str()
                        } else {
                            x.as_str()
                        }
                    })
                    .collect();
                (*m, crate::llvm_gate::llvm_printed(true, false, &w, true))
            }
            _ => (*m, l.clone()),
        }
    };
    let mut out: Vec<Numbered> = f[..k].iter().map(relabel).collect();
    out.extend(mid);
    out.extend(f[stop..].iter().map(relabel));
    Ok(crate::llvm_inline_hoist::hoisted(out, moved, t))
}

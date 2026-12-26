//! The inliner (#766): each `call void @f(...)` of a function the module
//! defines (`crate::gate_call`) replaced by `@f`'s lines, before any
//! reading (`crate::parse_body`). recant-smt inlines apart
//! (`llvm_inline`), to the same text byte for byte.
//!
//! **Order.** Innermost first, call sites in text order: a callee is
//! inlined whole (its own calls first) before it replaces its call; then
//! the caller's next call. Each replacement is site `s`, numbered from 0
//! across the whole inlining in the order the replacements are made, so
//! the text is a function of the module alone.
//!
//! **The callee.** A `define void` of the module whose lines pass the gate
//! whole (`crate::gate::function`); no call cycle, at most
//! [`MAX_INLINE_DEPTH`] calls deep and [`MAX_INLINE_LINES`] lines in all;
//! no `#dbg_` record, nothing `crate::panic_alloca` would rewrite, no
//! `noreturn` group; a labeled entry block; exactly one `ret void`; every
//! `alloca` in its entry block. Called from a later block of the caller
//! (as written), its `alloca`s go to the caller's entry block
//! (`crate::inline_hoist`, #1017).
//! The arguments match the parameters in number and first token (`ptr`,
//! `i32`, `i64`, `i128`). No attribute of the callee enters the caller.
//!
//! **The text.** Every callee line is read on its gate tokens and printed
//! as LLVM prints them (`crate::gate::printed`; its metadata attachments
//! are dropped): a parameter becomes its argument token for token (a
//! local, or an `i32` literal, #970; a whole token, so no name is cut
//! inside another, and the gate after the inliner refuses a literal where
//! no production takes one), the entry label the caller's block, every
//! other local name or label `L` becomes `inl.<s>.L` (a clash with a
//! caller name is refused). The entry block's
//! lines (its terminator too) replace the call in the caller's block. A
//! callee of one block ends there, its `ret void` dropped. Otherwise its
//! other blocks follow under their new labels, and the `ret void` of its
//! return block becomes the caller's lines after the call, to the
//! caller's terminator; a `phi` of the caller naming the caller's block
//! then names `inl.<s>.<return label>`. No new label is made.

use crate::gate_index::ModuleIndex;
use crate::lex::Tok;
use crate::target::Target;
use std::collections::HashSet;

/// The deepest chain of calls inlined.
pub(crate) const MAX_INLINE_DEPTH: usize = 4;
/// The most lines an inlined function may have.
pub(crate) const MAX_INLINE_LINES: usize = 16_384;

/// A line and its line in the module (for a refusal).
type Line = (usize, String);
/// A refusal: the module line and why.
type Fail = (usize, String);

/// The inlining of one function.
struct Inliner<'a, 'ir> {
    index: &'a ModuleIndex<'ir>,
    target: Target,
    noreturn: &'a [String],
    site: usize,
}

/// The gate's production and tokens of line `raw` (after the tail cut).
fn tokens(raw: &str, target: Target) -> Option<(&'static str, Vec<Tok>)> {
    let t = crate::line::text(raw).ok()?;
    crate::gate::gate(t, target).ok()
}

/// The label of line `raw`, if it is one.
fn label(raw: &str) -> Option<String> {
    let t = crate::line::text(raw).ok()?;
    let name = t.strip_suffix(':').filter(|_| !t.starts_with(' '))?;
    Some(name.to_string())
}

pub(crate) struct Stages {
    pub(crate) lines: Vec<String>,
    pub(crate) inlined: bool,
    pub(crate) panic_setup: bool,
}

/// Stages 1 to 4 of `crate::parse_body` on function `body` (its `define`
/// line at 0-based line `start` of `ir`, to its `}`; `noreturn` the
/// module's panic functions): panic-only setup dropped and the gate with
/// calls taken, each call inlined, then the gate again on the inlined
/// text (in the module with the function's lines replaced by it) with no
/// call taken. Returns the lines (`define` first) and whether any call was
/// inlined.
pub(crate) fn stages_info(
    index: &ModuleIndex<'_>,
    start: usize,
    body: &[&str],
    target: Target,
    noreturn: &[String],
) -> Result<Stages, Fail> {
    let clean = crate::panic_alloca::rewrite(body, noreturn, target);
    let panic_setup = clean.as_ref().is_some_and(|setup| setup.cold_only);
    let gated: Vec<String> = match clean {
        Some(setup) => setup.lines,
        None => body.iter().map(|l| l.to_string()).collect(),
    };
    let refs: Vec<&str> = gated.iter().map(String::as_str).collect();
    let has_call = crate::gate::function(index, start + 1, &refs, body, target, true).map_err(
        |(line, mut why)| {
            if let Some(reason) =
                crate::panic_alloca::refusal(&refs, noreturn, target).or_else(|| {
                    crate::ptr_use::check_stack((start + 1..).zip(refs.iter().copied()))
                        .err()
                        .map(|(_, why)| why)
                })
            {
                why.push_str(&format!(" ({reason})"));
            }
            (line, why)
        },
    )?;
    crate::gate_decl::dropped(index, start + 1, body, &gated, target)?;
    if !has_call {
        return Ok(Stages {
            lines: gated,
            inlined: false,
            panic_setup,
        });
    }
    let text = inline(index, start + 1, &refs, target, noreturn)?;
    let lines: Vec<&str> = text.iter().map(String::as_str).collect();
    crate::gate::function(index, start + 1, &lines, &lines, target, false)?;
    Ok(Stages {
        lines: text,
        inlined: true,
        panic_setup,
    })
}

/// The text of function `@symbol` of module `ir` after the inliner
/// (stages 1 to 4 of the lifter's passes), one line each, the `define`
/// line first; `Err` at the line refused. recant-smt's inliner writes the
/// same text (the parity test).
pub fn inlined(ir: &str, symbol: &str) -> Result<Vec<String>, (usize, String)> {
    inlined_info(ir, symbol).map(|(lines, _)| lines)
}

pub(crate) fn inlined_info(ir: &str, symbol: &str) -> Result<(Vec<String>, bool), (usize, String)> {
    let gated = crate::gate_text::gate(ir)?;
    let index = gated.index();
    let def = index
        .find_define_by_sym(symbol)
        .ok_or((0, format!("no function `@{symbol}`")))?;
    stages_info(
        index,
        def.start,
        &index.lines()[def.start..=def.end],
        gated.target(),
        index.noreturn(),
    )
    .map(|s| (s.lines, s.inlined))
}

/// Function `caller` (its `define` line at module line `first`, to its `}`,
/// after the gate) with every call inlined.
fn inline(
    index: &ModuleIndex<'_>,
    first: usize,
    caller: &[&str],
    target: Target,
    noreturn: &[String],
) -> Result<Vec<String>, Fail> {
    let mut me = Inliner {
        index,
        target,
        noreturn,
        site: 0,
    };
    let body = (first..)
        .zip(caller.iter().map(|l| l.to_string()))
        .collect();
    let out = me.expand(body, 0, &mut Vec::new())?;
    Ok(out.into_iter().map(|(_, l)| l).collect())
}

impl Inliner<'_, '_> {
    /// `body` with its calls inlined, `depth` calls deep below `stack`.
    fn expand(
        &mut self,
        mut body: Vec<Line>,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Result<Vec<Line>, Fail> {
        let entry = entries(&body, self.target)?;
        let mut k = 0;
        while let Some(i) = body.iter().position(|(_, l)| {
            tokens(l, self.target).is_some_and(|(p, _)| p == "call" || p == "call_arr")
        }) {
            let (prod, toks) = tokens(&body[i].1, self.target).unwrap_or(("", Vec::new()));
            let n = body[i].0;
            let f = crate::gate_call::callee(&toks)
                .unwrap_or_default()
                .to_string();
            if stack.contains(&f) {
                return Err((n, format!("a recursive call of `@{f}`")));
            }
            if depth >= MAX_INLINE_DEPTH {
                return Err((
                    n,
                    format!("a call of `@{f}` past {MAX_INLINE_DEPTH} calls deep"),
                ));
            }
            let value_call = prod == "call_arr";
            let callee = self.callee(n, &f, value_call)?;
            let call_args = crate::gate_call::arguments(&toks);
            let def_toks = tokens(&callee[0].1, self.target)
                .map(|g| g.1)
                .unwrap_or_default();
            let ps = params(&def_toks);
            if call_args.len() != ps.len() || call_args.iter().zip(&ps).any(|(a, p)| a.1 != p.1) {
                return Err((
                    n,
                    "arguments that are not the callee's parameters in number and type".into(),
                ));
            }
            crate::inline_arr::verify_call(&body, i, &callee[0].1, self.target)?;
            stack.push(f);
            let callee = self.expand(callee, depth + 1, stack)?;
            stack.pop();
            let site = self.site;
            self.site += 1;
            body = if value_call {
                crate::inline_val::splice_value(&body, i, &callee, (site, entry[k]), self.target)?
            } else {
                splice(&body, i, &callee, (site, entry[k]), self.target)?
            };
            if body.len() > MAX_INLINE_LINES {
                return Err((
                    n,
                    format!("an inlined function past {MAX_INLINE_LINES} lines"),
                ));
            }
            k += 1;
        }
        Ok(body)
    }

    /// The lines of callee `@f` (called on module line `n`), gated whole.
    fn callee(&self, n: usize, f: &str, value_call: bool) -> Result<Vec<Line>, Fail> {
        let def_entry = self.index.find_define_by_sym(f).ok_or((
            n,
            format!("the callee `@{f}` is no function the module defines"),
        ))?;
        let at = def_entry.start;
        let lines = &self.index.lines()[at..=def_entry.end];
        let why = |w: &str| Err((n, format!("the callee `@{f}`: {w}")));
        if crate::panic_alloca::rewrite(lines, self.noreturn, self.target).is_some() {
            return why("panic-only setup the panic pass would drop");
        }
        crate::gate::function(self.index, at + 1, lines, lines, self.target, true)?;
        let def = tokens(lines[0], self.target)
            .map(|g| g.1)
            .unwrap_or_default();
        let group = def.iter().find_map(|t| match t {
            Tok::Group(g) => Some(g.as_str()),
            _ => None,
        });
        let noreturn = group.and_then(|g| self.index.attr(g)).is_some_and(|ak| {
            self.index.lines()[ak]
                .split_whitespace()
                .any(|w| w == "noreturn")
        });
        if noreturn {
            return why("a `noreturn` function");
        }
        if value_call {
            if crate::inline_val::ret_type(&def).is_none() {
                return why("no integer result");
            }
        } else if def
            .iter()
            .position(|t| matches!(t, Tok::Global(_)))
            .and_then(|g| def.get(g - 1))
            != Some(&Tok::Word("void".into()))
        {
            return why("no `void` result");
        }
        Ok((at + 1..)
            .zip(lines.iter().map(|l| l.to_string()))
            .collect())
    }
}

/// For each call of `body` in text order, whether it is in the entry
/// block as written; `Err` at a call in a block with no label.
fn entries(body: &[Line], target: Target) -> Result<Vec<bool>, Fail> {
    let (mut out, mut block, mut first) = (Vec::new(), None::<String>, None::<String>);
    for (n, l) in body.iter().skip(1) {
        if let Some(b) = label(l) {
            first.get_or_insert(b.clone());
            block = Some(b);
        } else if tokens(l, target).is_some_and(|(p, _)| p == "call" || p == "call_arr") {
            match &block {
                Some(b) => out.push(Some(b) == first.as_ref()),
                None => return Err((*n, "a call in a block with no label".to_string())),
            }
        }
    }
    Ok(out)
}

/// The parameters of `define` tokens `def`: each name and first token.
fn params(def: &[Tok]) -> Vec<(String, String)> {
    let at = def
        .iter()
        .position(|t| matches!(t, Tok::Global(_)))
        .unwrap_or(def.len());
    crate::gate_call::uses(&def[at..])
}

/// `body` with the call on line `i` replaced by `callee`, site `site`
/// (`in_entry`: the call is in the caller's entry block as written).
fn splice(
    body: &[Line],
    i: usize,
    callee: &[Line],
    (site, in_entry): (usize, bool),
    target: Target,
) -> Result<Vec<Line>, Fail> {
    let n = body[i].0;
    let fail = |w: String| Err((n, w));
    let call = tokens(&body[i].1, target).map(|g| g.1).unwrap_or_default();
    let args = crate::gate_call::arguments(&call);
    let def = tokens(&callee[0].1, target)
        .map(|g| g.1)
        .unwrap_or_default();
    let ps = params(&def);
    let types = |v: Vec<&String>| v.into_iter().cloned().collect::<Vec<_>>();
    if types(args.iter().map(|x| &x.1).collect()) != types(ps.iter().map(|x| &x.1).collect()) {
        return fail("arguments that are not the callee's parameters in number and type".into());
    }
    let caller_blk = body[..i].iter().rev().find_map(|(_, l)| label(l));
    let Some(caller_blk) = caller_blk else {
        return fail("a call in a block with no label".into());
    };
    let inner = &callee[1..callee.len() - 1];
    let Some(entry) = inner.first().and_then(|(_, l)| label(l)) else {
        return fail("a callee whose entry block has no label".into());
    };
    let mut blocks: Vec<(String, Vec<Line>)> = Vec::new();
    for (m, l) in inner {
        match label(l) {
            Some(b) => blocks.push((b, Vec::new())),
            None => blocks
                .last_mut()
                .map(|b| b.1.push((*m, l.clone())))
                .unwrap_or_default(),
        }
    }
    let is = |l: &str, p: &str| tokens(l, target).is_some_and(|g| g.0 == p);
    let rets: Vec<usize> = (0..blocks.len())
        .filter(|&b| blocks[b].1.iter().any(|(_, l)| is(l, "ret")))
        .collect();
    let ret_lines = blocks
        .iter()
        .flat_map(|b| &b.1)
        .filter(|(_, l)| is(l, "ret"))
        .count();
    let (1, [r]) = (ret_lines, rets.as_slice()) else {
        return fail(format!(
            "a callee with {ret_lines} returns, not one `ret void`"
        ));
    };
    let allocas: Vec<usize> = (0..blocks.len())
        .filter(|&b| blocks[b].1.iter().any(|(_, l)| is(l, "alloca")))
        .collect();
    if allocas.iter().any(|&b| b != 0) {
        return fail("a callee `alloca` outside its entry block".into());
    }
    let hoist = !allocas.is_empty() && !in_entry;
    let mut hoisted: Vec<Line> = Vec::new();
    let prefix = format!("inl.{site}.");
    let mine: HashSet<String> = body.iter().flat_map(|(_, l)| names(l, target)).collect();
    let mut clash = None;
    let mut rename = |t: &Tok| -> Tok {
        match t {
            Tok::Local(v) => match ps.iter().position(|p| p.0 == *v) {
                Some(k) => args[k].0.clone(),
                None if *v == entry => Tok::Local(caller_blk.clone()),
                None => {
                    let x = format!("{prefix}{v}");
                    if mine.contains(&x) {
                        clash = Some(x.clone());
                    }
                    Tok::Local(x)
                }
            },
            t => t.clone(),
        }
    };
    let mut renamed = |m: usize, l: &str| -> Option<Line> {
        let (p, toks) = tokens(l, target)?;
        if p == "blank" || p == "debug" {
            return None;
        }
        let toks: Vec<Tok> = toks.iter().map(&mut rename).collect();
        Some((m, crate::gate::printed("  ", &toks, p == "phi")))
    };
    let j = i
        + 1
        + body[i + 1..]
            .iter()
            .position(|(_, l)| label(l).is_some() || l.starts_with('}'))
            .unwrap_or(0);
    let mut out: Vec<Line> = body[..i].to_vec();
    let mut rest = Some(&body[i + 1..j]);
    for (b, (lbl, ls)) in blocks.iter().enumerate() {
        if b > 0 {
            out.push((callee[0].0, format!("{prefix}{lbl}:")));
        }
        for (m, l) in ls {
            if is(l, "ret") {
                out.extend(rest.take().unwrap_or_default().iter().cloned());
            } else if hoist && is(l, "alloca") {
                hoisted.extend(renamed(*m, l));
            } else {
                out.extend(renamed(*m, l));
            }
        }
    }
    if let Some(x) = clash {
        return fail(format!("an inlined name `%{x}` the caller has"));
    }
    let tail = &body[j..];
    let place = |out| Ok(crate::inline_hoist::place(out, hoisted, target));
    if *r == 0 {
        out.extend(tail.iter().cloned());
        return place(out);
    }
    let moved = format!("{prefix}{}", blocks[*r].0);
    let fix = |(m, l): &Line| -> Line {
        match tokens(l, target) {
            Some(("phi", toks)) if toks.contains(&Tok::Local(caller_blk.clone())) => {
                let to = |t: &Tok| match t {
                    Tok::Local(v) if *v == caller_blk => Tok::Local(moved.clone()),
                    t => t.clone(),
                };
                let toks: Vec<Tok> = toks.iter().map(to).collect();
                (*m, crate::gate::printed("  ", &toks, true))
            }
            _ => (*m, l.clone()),
        }
    };
    let (before, spliced) = out.split_at(i);
    let before: Vec<Line> = before.iter().map(fix).collect();
    let spliced = spliced.to_vec();
    place(
        before
            .into_iter()
            .chain(spliced)
            .chain(tail.iter().map(fix))
            .collect(),
    )
}

/// The local names and labels line `raw` names.
fn names(raw: &str, target: Target) -> Vec<String> {
    let toks = tokens(raw, target).map(|g| g.1).unwrap_or_default();
    toks.into_iter()
        .filter_map(|t| match t {
            Tok::Local(n) | Tok::Label(n) => Some(n),
            _ => None,
        })
        .collect()
}

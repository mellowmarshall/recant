//! Inlining splice for integer-returning call-with-array sites (`call_arr`,
//! #507).

use crate::lex::Tok;
use crate::target::Target;
use std::collections::HashSet;

type Line = (usize, String);
type Fail = (usize, String);

/// Return type word (`i1`, `i8`, `i16`, `i32`, `i64`) of a `define` or
/// `call_arr` token slice.
pub(crate) fn ret_type(toks: &[Tok]) -> Option<&str> {
    let at = toks.iter().position(|t| matches!(t, Tok::Global(_)))?;
    match toks.get(at.checked_sub(1)?) {
        Some(Tok::Word(w)) if matches!(w.as_str(), "i1" | "i8" | "i16" | "i32" | "i64") => {
            Some(w.as_str())
        }
        _ => None,
    }
}

fn tokens(raw: &str, target: Target) -> Option<(&'static str, Vec<Tok>)> {
    let t = crate::line::text(raw).ok()?;
    crate::gate::gate(t, target).ok()
}

fn label(raw: &str) -> Option<String> {
    let t = crate::line::text(raw).ok()?;
    t.strip_suffix(':')
        .filter(|_| !t.starts_with(' '))
        .map(str::to_string)
}

fn names(raw: &str, target: Target) -> Vec<String> {
    let toks = tokens(raw, target).map(|g| g.1).unwrap_or_default();
    toks.into_iter()
        .filter_map(|t| match t {
            Tok::Local(n) | Tok::Label(n) => Some(n),
            _ => None,
        })
        .collect()
}

fn ret_copy_line(res: &str, ret_ty: &str, val: &Tok) -> String {
    let v = val.show();
    if ret_ty == "i1" {
        format!("  %{res} = xor i1 {v}, false")
    } else {
        format!("  %{res} = add {ret_ty} {v}, 0")
    }
}

/// Splice a value-returning `call_arr` at `body[i]` with `callee`.
pub(crate) fn splice_value(
    body: &[Line],
    i: usize,
    callee: &[Line],
    (site, in_entry): (usize, bool),
    target: Target,
) -> Result<Vec<Line>, Fail> {
    let n = body[i].0;
    let fail = |w: String| Err((n, w));
    let call = tokens(&body[i].1, target).map(|g| g.1).unwrap_or_default();
    let Some(Tok::Local(res_name)) = call.first().cloned() else {
        return fail("expected result name on value call".into());
    };
    let def = tokens(&callee[0].1, target)
        .map(|g| g.1)
        .unwrap_or_default();
    let Some(ret_ty) = ret_type(&def).map(str::to_string) else {
        return fail("callee has no supported integer result".into());
    };
    if ret_type(&call) != Some(ret_ty.as_str()) {
        return fail("call result type does not match callee result type".into());
    }
    let args = crate::gate_call::arguments(&call);
    let at = def
        .iter()
        .position(|t| matches!(t, Tok::Global(_)))
        .unwrap_or(def.len());
    let ps = crate::gate_call::uses(&def[at..]);
    let types = |v: Vec<&String>| v.into_iter().cloned().collect::<Vec<_>>();
    if types(args.iter().map(|x| &x.1).collect()) != types(ps.iter().map(|x| &x.1).collect()) {
        return fail("arguments that are not the callee's parameters in number and type".into());
    }
    let Some(caller_blk) = body[..i].iter().rev().find_map(|(_, l)| label(l)) else {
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
            None => {
                if let Some(b) = blocks.last_mut() {
                    b.1.push((*m, l.clone()));
                }
            }
        }
    }
    let is = |l: &str, p: &str| tokens(l, target).is_some_and(|g| g.0 == p);
    let ret_lines = blocks
        .iter()
        .flat_map(|b| &b.1)
        .filter(|(_, l)| is(l, "ret"))
        .count();
    if ret_lines == 0 {
        return fail("a callee with no return".into());
    }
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
    let j = i
        + 1
        + body[i + 1..]
            .iter()
            .position(|(_, l)| label(l).is_some() || l.starts_with('}'))
            .unwrap_or(0);
    let mut out: Vec<Line> = body[..i].to_vec();
    let multi = ret_lines > 1;
    let cont = format!("{prefix}ret");
    if multi && mine.contains(&cont) {
        return fail(format!("an inlined name `%{cont}` the caller has"));
    }
    if multi
        && (blocks.iter().skip(1).any(|(l, _)| l == "ret")
            || inner
                .iter()
                .flat_map(|(_, l)| names(l, target))
                .any(|v| v == "ret" && v != entry && !ps.iter().any(|p| p.0 == v)))
    {
        return fail(format!("an inlined name `%{cont}` clashes with the callee"));
    }
    let mut phi_in: Vec<(String, String)> = Vec::new();
    let mut single_ret_blk = 0usize;
    let mut rest = Some(&body[i + 1..j]);
    for (b, (lbl, ls)) in blocks.iter().enumerate() {
        let cur_lbl = if b == 0 {
            caller_blk.clone()
        } else {
            out.push((callee[0].0, format!("{prefix}{lbl}:")));
            format!("{prefix}{lbl}")
        };
        for (m, l) in ls {
            let Some((p, toks)) = tokens(l, target) else {
                continue;
            };
            if p == "blank" || p == "debug" {
                continue;
            }
            let rtoks: Vec<Tok> = toks.iter().map(&mut rename).collect();
            if p == "ret" {
                let Some(val) = rtoks.get(2) else {
                    return fail("malformed `ret` in value-returning callee".into());
                };
                if multi {
                    out.push((*m, format!("  br label %{cont}")));
                    phi_in.push((val.show(), cur_lbl.clone()));
                } else {
                    single_ret_blk = b;
                    out.push((*m, ret_copy_line(&res_name, &ret_ty, val)));
                    out.extend(rest.take().unwrap_or_default().iter().cloned());
                }
            } else if hoist && p == "alloca" {
                hoisted.push((*m, crate::gate::printed("  ", &rtoks, false)));
            } else {
                out.push((*m, crate::gate::printed("  ", &rtoks, p == "phi")));
            }
        }
    }
    if let Some(x) = clash {
        return fail(format!("an inlined name `%{x}` the caller has"));
    }
    if multi {
        out.push((n, format!("{cont}:")));
        let edges: Vec<String> = phi_in
            .iter()
            .map(|(v, b)| format!("[ {v}, %{b} ]"))
            .collect();
        out.push((
            n,
            format!("  %{res_name} = phi {ret_ty} {}", edges.join(", ")),
        ));
        out.extend(rest.take().unwrap_or_default().iter().cloned());
    }
    let tail = &body[j..];
    let place = |out| Ok(crate::inline_hoist::place(out, hoisted, target));
    if !multi && single_ret_blk == 0 {
        out.extend(tail.iter().cloned());
        return place(out);
    }
    let moved = if multi {
        cont
    } else {
        format!("{prefix}{}", blocks[single_ret_blk].0)
    };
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

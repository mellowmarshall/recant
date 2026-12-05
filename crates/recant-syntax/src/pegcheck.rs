//! The checks the generator makes for the PEG reading of the grammar
//! (ordered alternatives, greedy repetition): a grammar that passes cannot
//! make the engine recurse without end, and the cheap cases of an
//! alternative that can never be taken are refused.
//!
//! - No production is left recursive (it could call itself again without
//!   reading a symbol).
//! - No alternative that matches the empty input comes before another one.
//! - No literal alternative hides a later one: at the lexical level an
//!   earlier terminal that is a prefix of a later one (`"<" | "<<"`), at
//!   the syntactic level the same terminal twice. A literal is a terminal,
//!   or a production whose whole body is one.
//! - Special sequences stand where the engine reads them: the character
//!   sets only in lexical productions, `? keyword ?` only as the right side
//!   of an exception in a lexical production.
//!
//! Not checked: an alternative that hides a later one through repetition
//! or nesting (`decimal literal | hex literal` takes `0` from `0x1f`).

use crate::ebnf::{Expr, Production};
use std::collections::{BTreeMap, BTreeSet};

/// Check `prods` (with their index `defs`; `lexical` names the lexical
/// productions).
pub fn check(
    prods: &[Production],
    defs: &BTreeMap<&str, &Production>,
    lexical: &BTreeSet<&str>,
) -> Result<(), String> {
    let empty = nullable(prods);
    for p in prods {
        let lex = lexical.contains(p.name.as_str());
        alternatives(&p.body, lex, defs, &empty).map_err(|e| format!("{}: {e}", p.name))?;
        specials(&p.body, lex, false).map_err(|e| format!("{}: {e}", p.name))?;
    }
    for p in prods {
        let mut path = vec![p.name.as_str()];
        if let Some(cycle) = left_cycle(&p.name, &mut path, defs, &empty) {
            return Err(format!(
                "{} is left recursive: {}",
                p.name,
                cycle.join(" -> ")
            ));
        }
    }
    Ok(())
}

/// The productions that can match the empty input.
fn nullable(prods: &[Production]) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    loop {
        let before = set.len();
        for p in prods {
            if empty(&p.body, &set) {
                set.insert(p.name.clone());
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

fn empty(e: &Expr, set: &BTreeSet<String>) -> bool {
    match e {
        Expr::Seq(xs) => xs.iter().all(|x| empty(x, set)),
        Expr::Alt(xs) => xs.iter().any(|x| empty(x, set)),
        Expr::Opt(_) | Expr::Rep(_) => true,
        Expr::Special(s) => matches!(s.as_str(), "line boundary" | "modern edition"),
        Expr::Term(_) => false,
        Expr::Ref(n) => set.contains(n),
        Expr::Except(a, _) => empty(a, set),
    }
}

/// The productions `e` can call before it reads a symbol.
fn left_refs<'e>(e: &'e Expr, set: &BTreeSet<String>, out: &mut Vec<&'e str>) {
    match e {
        Expr::Seq(xs) => {
            for x in xs {
                left_refs(x, set, out);
                if !empty(x, set) {
                    break;
                }
            }
        }
        Expr::Alt(xs) => xs.iter().for_each(|x| left_refs(x, set, out)),
        Expr::Opt(a) | Expr::Rep(a) | Expr::Except(a, _) => left_refs(a, set, out),
        Expr::Ref(n) => out.push(n),
        Expr::Term(_) | Expr::Special(_) => {}
    }
}

/// A path from `path`'s last production back to `target` through left
/// calls, if there is one.
fn left_cycle<'a>(
    target: &str,
    path: &mut Vec<&'a str>,
    defs: &BTreeMap<&str, &'a Production>,
    set: &BTreeSet<String>,
) -> Option<Vec<String>> {
    let here = *path.last()?;
    let mut refs = Vec::new();
    left_refs(&defs.get(here)?.body, set, &mut refs);
    for r in refs {
        if r == target {
            let mut cycle: Vec<String> = path.iter().map(ToString::to_string).collect();
            cycle.push(r.to_string());
            return Some(cycle);
        }
        let Some(prod) = defs.get(r) else {
            continue;
        };
        let name = prod.name.as_str();
        if path.contains(&name) {
            continue;
        }
        path.push(name);
        if let Some(c) = left_cycle(target, path, defs, set) {
            return Some(c);
        }
        path.pop();
    }
    None
}

/// The terminal `e` is, directly or as the whole body of a production.
fn literal<'e>(e: &'e Expr, defs: &BTreeMap<&str, &'e Production>) -> Option<&'e str> {
    match e {
        Expr::Term(t) => Some(t),
        Expr::Ref(n) => match &defs.get(n.as_str())?.body {
            Expr::Term(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

fn alternatives(
    e: &Expr,
    lex: bool,
    defs: &BTreeMap<&str, &Production>,
    set: &BTreeSet<String>,
) -> Result<(), String> {
    match e {
        Expr::Alt(xs) => {
            for (i, x) in xs.iter().enumerate() {
                if i + 1 < xs.len() && empty(x, set) {
                    return Err(format!(
                        "alternative {} matches the empty input and hides the ones after it",
                        i + 1
                    ));
                }
                let Some(a) = literal(x, defs) else { continue };
                for y in &xs[i + 1..] {
                    let Some(b) = literal(y, defs) else { continue };
                    if a == b || (lex && b.starts_with(a)) {
                        return Err(format!("the alternative \"{a}\" hides the later \"{b}\""));
                    }
                }
            }
            xs.iter().try_for_each(|x| alternatives(x, lex, defs, set))
        }
        Expr::Seq(xs) => xs.iter().try_for_each(|x| alternatives(x, lex, defs, set)),
        Expr::Opt(a) | Expr::Rep(a) => alternatives(a, lex, defs, set),
        Expr::Except(a, b) => alternatives(a, lex, defs, set).and(alternatives(b, lex, defs, set)),
        Expr::Term(_) | Expr::Ref(_) | Expr::Special(_) => Ok(()),
    }
}

fn specials(e: &Expr, lex: bool, except_right: bool) -> Result<(), String> {
    match e {
        Expr::Special(s) if s == "keyword" && !(lex && except_right) => Err(String::from(
            "? keyword ? stands only on the right of \"-\" in a lexical production",
        )),
        Expr::Special(s) if matches!(s.as_str(), "line boundary" | "modern edition") && lex => Err(
            String::from("? line boundary ? stands only in a syntactic production"),
        ),
        Expr::Special(s) if matches!(s.as_str(), "line boundary" | "modern edition") => Ok(()),
        Expr::Special(s) if !lex => Err(format!(
            "? {s} ? stands only in a lexical production (the syntactic level reads tokens)"
        )),
        Expr::Seq(xs) | Expr::Alt(xs) => xs.iter().try_for_each(|x| specials(x, lex, false)),
        Expr::Opt(a) | Expr::Rep(a) => specials(a, lex, false),
        Expr::Except(a, b) => specials(a, lex, false).and(specials(b, lex, true)),
        Expr::Term(_) | Expr::Ref(_) | Expr::Special(_) => Ok(()),
    }
}

//! Parse the definitions of a specification and write their laws.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::text::{is_word_byte, norm_nat, pred, qualify, split_top, subst, subst_skip};

/// The generated laws file and proofs file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    /// One `law NAME_def` per definition.
    pub laws: String,
    /// One `def DEFS.NAME_def` proof per law.
    pub proofs: String,
    /// Number of laws.
    pub count: usize,
}

type Fields = Vec<(String, String)>;
type Head = (String, Vec<(String, String)>, String);

struct Spec {
    ctors: BTreeMap<String, Fields>,
    names: BTreeSet<String>,
    defs: Vec<(Head, Vec<String>)>,
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

fn parse_ctor_fields(name: &str, inner: &str) -> Result<Fields, String> {
    let mut fields = Vec::new();
    for raw in inner.split(',') {
        let f = raw.trim();
        if f.is_empty() {
            continue;
        }
        let Some((fname, ftype)) = f.split_once(':') else {
            return Err(format!("{name}: field without a type: {f}"));
        };
        let fname = fname.trim();
        let ftype = ftype.trim();
        if fname.is_empty() || ftype.is_empty() {
            return Err(format!("{name}: field without a type: {f}"));
        }
        fields.push((fname.to_string(), ftype.to_string()));
    }
    Ok(fields)
}

fn parse(src: &str) -> Result<Spec, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut ctors: BTreeMap<String, Fields> = BTreeMap::new();
    let mut types = BTreeSet::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(rest) = lines[i]
            .strip_prefix("type ")
            .and_then(|r| r.strip_suffix(" is Data:"))
        {
            types.insert(rest.trim().to_string());
            i += 1;
            while i < lines.len() && lines[i].starts_with("  ") {
                let s = lines[i].trim();
                if let (Some(b), true) = (s.find('{'), s.ends_with('}')) {
                    let name = &s[..b];
                    if !name.is_empty() && name.bytes().all(is_word_byte) {
                        let fields = parse_ctor_fields(name, &s[b + 1..s.len() - 1])?;
                        ctors.insert(name.to_string(), fields);
                    }
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    let mut defs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].starts_with("def ") {
            let mut head = lines[i].to_string();
            let mut j = i + 1;
            while !head.trim_end().ends_with(':') {
                if j >= lines.len() {
                    return Err(format!("unterminated def header: {head}"));
                }
                head.push(' ');
                head.push_str(lines[j].trim());
                j += 1;
            }
            let mut body = Vec::new();
            while j < lines.len() && (lines[j].starts_with(' ') || lines[j].trim().is_empty()) {
                body.push(lines[j].to_string());
                j += 1;
            }
            while body.last().is_some_and(|l: &String| l.trim().is_empty()) {
                body.pop();
            }
            defs.push((parse_head(&head)?, body));
            i = j;
            continue;
        }
        i += 1;
    }
    let mut names: BTreeSet<String> = ctors.keys().cloned().collect();
    names.extend(types);
    for ((name, _, _), _) in &defs {
        names.insert(name.clone());
    }
    ctors.insert("True".into(), vec![]);
    ctors.insert("False".into(), vec![]);
    ctors.insert("U32".into(), vec![("w".into(), "Word(32n)".into())]);
    Ok(Spec { ctors, names, defs })
}

fn parse_head(head: &str) -> Result<Head, String> {
    let rest = head.strip_prefix("def ").unwrap_or(head);
    let arrow_pos = rest.find(" -> ").unwrap_or(rest.len());
    let Some(open) = rest[..arrow_pos].find('(') else {
        return Err(format!("no parameter list: {head}"));
    };
    let name = rest[..open].trim().to_string();
    if name.is_empty() {
        return Err(format!("missing definition name: {head}"));
    }
    let Some(arrow) = rest.rfind(") -> ").filter(|&a| a > open) else {
        return Err(format!("{name}: no return type"));
    };
    let ret = rest[arrow + ") -> ".len()..]
        .trim_end()
        .trim_end_matches(':')
        .trim()
        .to_string();
    if ret.is_empty() {
        return Err(format!("{name}: no return type"));
    }
    let mut params = Vec::new();
    for p in split_top(&rest[open + 1..arrow], ',') {
        let p = p.trim_start_matches(['+', '-']);
        let Some((n, t)) = p.split_once(':') else {
            return Err(format!("{name}: parameter without a type: {p}"));
        };
        let n = n.trim();
        let t = t.trim();
        if n.is_empty() || t.is_empty() {
            return Err(format!("{name}: parameter without a type: {p}"));
        }
        params.push((n.to_string(), t.to_string()));
    }
    Ok((name, params, ret))
}

struct Clause {
    sub: BTreeMap<String, String>,
    vars: Vec<(String, String)>,
    expr: String,
}

type Pattern = (String, Vec<(String, String)>);

fn is_ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn check_field(ctx: &str, pat: &str, field: &str) -> Result<(), String> {
    if !is_ident(field) {
        return Err(format!(
            "{ctx}: unsupported pattern field {field:?} in {pat}"
        ));
    }
    Ok(())
}

fn parse_pat(spec: &Spec, ctx: &str, p: &str, ty: &str) -> Result<Pattern, String> {
    let p = p.trim();
    if p.len() > 1 && p.ends_with('n') && p[..p.len() - 1].chars().all(|c| c.is_ascii_digit()) {
        return Ok((p.to_string(), vec![]));
    }
    if let Some(v) = p.strip_prefix("1n+") {
        check_field(ctx, p, v)?;
        return Ok((p.to_string(), vec![(v.to_string(), "Nat".to_string())]));
    }
    let b = p
        .find('{')
        .filter(|_| p.ends_with('}'))
        .ok_or(format!("{ctx}: unsupported pattern {p}"))?;
    let c = &p[..b];
    let args = split_top(&p[b + 1..p.len() - 1], ',');
    for a in &args {
        check_field(ctx, p, a)?;
    }
    if c == "WCon" {
        let inner = ty
            .strip_prefix("Word(")
            .and_then(|x| x.strip_suffix(')'))
            .ok_or(format!("{ctx}: WCon pattern on a value of type {ty:?}"))?;
        let w = pred(inner).ok_or(format!("{ctx}: no predecessor of the Word size {inner}"))?;
        if args.len() != 2 {
            return Err(format!("{ctx}: WCon pattern needs two fields: {p}"));
        }
        return Ok((
            p.to_string(),
            vec![
                (args[0].clone(), "Bool".into()),
                (args[1].clone(), format!("Word({w})")),
            ],
        ));
    }
    if c == "WNil" {
        if !args.is_empty() {
            return Err(format!("{ctx}: WNil pattern takes no fields: {p}"));
        }
        return Ok((p.to_string(), vec![]));
    }
    let fields = spec
        .ctors
        .get(c)
        .ok_or(format!("{ctx}: unknown constructor {c}"))?;
    if fields.len() != args.len() {
        return Err(format!(
            "{ctx}: {c} has {} fields, the pattern {}",
            fields.len(),
            args.len()
        ));
    }
    Ok((
        p.to_string(),
        args.iter()
            .zip(fields)
            .map(|(a, (_, ft))| (a.clone(), ft.clone()))
            .collect(),
    ))
}

fn split_pats(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (idx, ch) in s.char_indices() {
        if matches!(ch, '(' | '{') {
            depth += 1;
        }
        if matches!(ch, ')' | '}') {
            depth = depth.saturating_sub(1);
        }
        if ch.is_ascii_whitespace() && depth == 0 {
            if let Some(st) = start.take() {
                out.push(s[st..idx].to_string());
            }
            continue;
        }
        if start.is_none() {
            start = Some(idx);
        }
    }
    if let Some(st) = start {
        out.push(s[st..].to_string());
    }
    out
}

fn walk(
    spec: &Spec,
    ctx: &str,
    body: &[String],
    sub: &BTreeMap<String, String>,
    vars: &[(String, String)],
    out: &mut Vec<Clause>,
) -> Result<(), String> {
    let lines: Vec<&String> = body.iter().filter(|l| !l.trim().is_empty()).collect();
    if let Some(l) = lines.iter().find(|l| l.contains('#')) {
        return Err(format!(
            "{ctx}: comments inside a definition body are not supported: {}",
            l.trim()
        ));
    }
    let s = lines.first().ok_or(format!("{ctx}: empty body"))?.trim();
    if let Some(m) = s.strip_prefix("match ") {
        let scr: Vec<&str> = m.trim_end_matches(':').split_whitespace().collect();
        if scr.is_empty() {
            return Err(format!("{ctx}: match without scrutinee"));
        }
        if lines.len() <= 1 {
            return Err(format!("{ctx}: match without cases"));
        }
        let mut k = 1;
        while k < lines.len() {
            let cl = lines[k];
            let cs = cl.trim();
            let cind = indent(cl);
            let inner = cs
                .strip_prefix("case ")
                .ok_or(format!("{ctx}: expected a case: {cs}"))?
                .trim_end_matches(':');
            let pats = if scr.len() > 1 {
                split_pats(inner)
            } else {
                vec![inner.to_string()]
            };
            if pats.len() != scr.len() {
                return Err(format!(
                    "{ctx}: {} scrutinees, {} patterns: {cs}",
                    scr.len(),
                    pats.len()
                ));
            }
            let mut sub2 = sub.clone();
            let mut vars2: Vec<(String, String)> = vars.to_vec();
            for (sv, pt) in scr.iter().zip(&pats) {
                let sty = vars2
                    .iter()
                    .rev()
                    .find(|(n, _)| n == sv)
                    .map(|(_, t)| t.clone());
                let ty = subst(
                    &sty.ok_or(format!(
                        "{ctx}: match on {sv}, which is not a parameter or pattern field"
                    ))?,
                    &sub2,
                );
                let (term, pv) = parse_pat(spec, ctx, pt, &ty)?;
                // a pattern field that reuses a name in scope (including any
                // current or enclosing match scrutinee) would merge or
                // corrupt substituted variables
                for (n, _) in &pv {
                    if vars2.iter().any(|(m, _)| m == n)
                        || sub2.contains_key(n)
                        || pv.iter().filter(|(m, _)| m == n).count() > 1
                    {
                        return Err(format!(
                            "{ctx}: the pattern field {n} shadows a name in scope: {cs}"
                        ));
                    }
                }
                sub2.insert(sv.to_string(), term);
                vars2.retain(|(n, _)| n != sv);
                vars2.extend(pv);
            }
            let mut k2 = k + 1;
            let mut blk = Vec::new();
            while k2 < lines.len() && indent(lines[k2]) > cind {
                blk.push(lines[k2].clone());
                k2 += 1;
            }
            walk(spec, ctx, &blk, &sub2, &vars2, out)?;
            k = k2;
        }
    } else {
        let expr = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
        out.push(Clause {
            sub: sub.clone(),
            vars: vars.to_vec(),
            expr,
        });
    }
    Ok(())
}

fn fixpoint<'a>(
    ctx: &str,
    start: &'a str,
    sub: &BTreeMap<String, String>,
    skip: Option<&str>,
) -> Result<Cow<'a, str>, String> {
    let mut cur = Cow::Borrowed(start);
    for _ in 0..40 {
        let Some(next) = subst_skip(&cur, sub, skip) else {
            return Ok(cur);
        };
        cur = Cow::Owned(next);
    }
    if subst_skip(&cur, sub, skip).is_none() {
        return Ok(cur);
    }
    Err(format!("{ctx}: substitution did not converge: {start}"))
}

fn natish(t: &str) -> bool {
    let mut any = false;
    for b in t.bytes() {
        if b == b' ' {
            continue;
        }
        if !(is_word_byte(b) || b == b'+') {
            return false;
        }
        any = true;
    }
    any
}

/// Generate the definition laws of `src` (definitions in `skip` excepted),
/// naming the specification module `alias` and the laws module `laws`.
/// Fails with a message naming the definition on syntax the generator does
/// not handle, instead of writing a broken law.
pub fn generate(
    src: &str,
    alias: &str,
    laws_alias: &str,
    skip: &[&str],
) -> Result<Generated, String> {
    let spec = parse(src)?;
    let mut laws = Vec::new();
    let mut proofs = Vec::new();
    for ((name, params, ret), body) in &spec.defs {
        if skip.contains(&name.as_str()) {
            continue;
        }
        let mut clauses = Vec::new();
        walk(&spec, name, body, &BTreeMap::new(), params, &mut clauses)?;
        let many = clauses.len() > 1;
        let mut eqs = Vec::new();
        let mut fors = Vec::new();
        for (ci, c) in clauses.iter().enumerate() {
            let ren: BTreeMap<String, String> = c
                .vars
                .iter()
                .map(|(v, _)| {
                    (
                        v.clone(),
                        if many { format!("{v}_{ci}") } else { v.clone() },
                    )
                })
                .collect();
            let local: BTreeSet<String> = ren.values().cloned().collect();
            let mut args = Vec::with_capacity(params.len());
            for (pn, _) in params {
                let init = c.sub.get(pn).unwrap_or(pn);
                let t = fixpoint(name, init, &c.sub, Some(pn.as_str()))?;
                let t = if natish(&t) {
                    let norm = norm_nat(&t).map_err(|e| format!("{name}: {e}"))?;
                    Cow::Owned(norm)
                } else {
                    t
                };
                let renamed = subst_skip(&t, &ren, None);
                let arg = renamed.as_deref().unwrap_or(&t);
                args.push(qualify(arg, &spec.names, &local, alias));
            }
            let emit = |text: &str| -> Result<String, String> {
                let fixed = fixpoint(name, text, &c.sub, None)?;
                let renamed = subst_skip(&fixed, &ren, None);
                let src_text = renamed.as_deref().unwrap_or(&fixed);
                Ok(qualify(src_text, &spec.names, &local, alias))
            };
            let lhs = format!("{alias}.{name}({})", args.join(", "));
            // a matched scrutinee in the body stands for its pattern
            let rhs = emit(&c.expr)?;
            let rty = emit(ret)?;
            eqs.push(format!("{{{lhs} == {rhs} : {rty}}}"));
            for (v, t) in &c.vars {
                fors.push((ren[v].clone(), emit(t)?));
            }
        }
        let mut law = format!("# [def] {name}\nlaw {name}_def:\n");
        for (v, t) in &fors {
            law.push_str(&format!("  for +{v}: {t}\n"));
        }
        law.push_str(&format!("  {}\n", eqs.join(" &\n    ")));
        laws.push(law);
        let fv: Vec<&str> = fors.iter().map(|(v, _)| v.as_str()).collect();
        let pr = if eqs.len() == 1 {
            "{==}".to_string()
        } else {
            format!("({})", vec!["{==}"; eqs.len()].join(", "))
        };
        proofs.push(format!(
            "def {laws_alias}.{name}_def({}):\n  {pr}\n",
            fv.join(", ")
        ));
    }
    Ok(Generated {
        count: laws.len(),
        laws: laws.join("\n"),
        proofs: proofs.join("\n"),
    })
}

#[cfg(test)]
#[path = "laws_tests.rs"]
mod tests;

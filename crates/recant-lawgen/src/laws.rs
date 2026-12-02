//! Parse the definitions of a specification and write their laws.

use std::collections::{BTreeMap, BTreeSet};

use crate::text::{norm_nat, pred, qualify, split_top, subst};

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

struct Spec {
    ctors: BTreeMap<String, Fields>,
    names: BTreeSet<String>,
    defs: Vec<(String, Vec<String>)>,
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

fn parse(src: &str) -> Spec {
    let lines: Vec<&str> = src.split('\n').collect();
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
                    if !name.is_empty() && name.chars().all(crate::text::is_word) {
                        let mut fields = Vec::new();
                        for f in s[b + 1..s.len() - 1]
                            .split(',')
                            .map(str::trim)
                            .filter(|x| !x.is_empty())
                        {
                            let (fname, ftype) = f.split_once(':').expect("field type");
                            fields.push((fname.trim().to_string(), ftype.trim().to_string()));
                        }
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
            defs.push((head, body));
            i = j;
            continue;
        }
        i += 1;
    }
    let mut names: BTreeSet<String> = ctors.keys().cloned().collect();
    names.extend(types);
    for (head, _) in &defs {
        names.insert(head["def ".len()..head.find('(').expect("(")].to_string());
    }
    ctors.insert("True".into(), vec![]);
    ctors.insert("False".into(), vec![]);
    ctors.insert("U32".into(), vec![("w".into(), "Word(32n)".into())]);
    Spec { ctors, names, defs }
}

type Head = (String, Vec<(String, String)>, String);

fn parse_head(head: &str) -> Result<Head, String> {
    let open = head.find('(').ok_or(format!("no parameter list: {head}"))?;
    let name = head["def ".len()..open].to_string();
    let arrow = head
        .rfind(") -> ")
        .ok_or(format!("{name}: no return type"))?;
    let ret = head[arrow + ") -> ".len()..]
        .trim_end()
        .trim_end_matches(':')
        .to_string();
    let mut params = Vec::new();
    for p in split_top(&head[open + 1..arrow], ',') {
        let p = p.trim_start_matches(['+', '-']);
        let (n, t) = p
            .split_once(':')
            .ok_or(format!("{name}: parameter without a type: {p}"))?;
        params.push((n.trim().to_string(), t.trim().to_string()));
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
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in s.chars() {
        if "({".contains(ch) {
            depth += 1;
        }
        if ")}".contains(ch) {
            depth -= 1;
        }
        if ch == ' ' && depth == 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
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

fn fixpoint(mut t: String, sub: &BTreeMap<String, String>) -> String {
    for _ in 0..40 {
        let t2 = subst(&t, sub);
        if t2 == t {
            break;
        }
        t = t2;
    }
    t
}

fn natish(t: &str) -> bool {
    let t: String = t.chars().filter(|c| *c != ' ').collect();
    !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+')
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
    let spec = parse(src);
    let mut laws = Vec::new();
    let mut proofs = Vec::new();
    for (head, body) in &spec.defs {
        let (name, params, ret) = parse_head(head)?;
        if skip.contains(&name.as_str()) {
            continue;
        }
        let mut clauses = Vec::new();
        walk(&spec, &name, body, &BTreeMap::new(), &params, &mut clauses)?;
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
            let args: Vec<String> = params
                .iter()
                .map(|(pn, _)| {
                    let others: BTreeMap<String, String> = c
                        .sub
                        .iter()
                        .filter(|(k, _)| *k != pn)
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    let t = fixpoint(
                        c.sub.get(pn).cloned().unwrap_or_else(|| pn.clone()),
                        &others,
                    );
                    let t = if natish(&t) { norm_nat(&t) } else { t };
                    qualify(&subst(&t, &ren), &spec.names, &local, alias)
                })
                .collect();
            let lhs = format!("{alias}.{name}({})", args.join(", "));
            // a matched scrutinee in the body stands for its pattern
            let rhs = qualify(
                &subst(&fixpoint(c.expr.clone(), &c.sub), &ren),
                &spec.names,
                &local,
                alias,
            );
            let rty = qualify(
                &subst(&fixpoint(ret.clone(), &c.sub), &ren),
                &spec.names,
                &local,
                alias,
            );
            eqs.push(format!("{{{lhs} == {rhs} : {rty}}}"));
            for (v, t) in &c.vars {
                fors.push((
                    ren[v].clone(),
                    qualify(
                        &subst(&fixpoint(t.clone(), &c.sub), &ren),
                        &spec.names,
                        &local,
                        alias,
                    ),
                ));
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

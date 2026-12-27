//! Reduce the emitted unary Bend calls, using lawgen's match-tree expansion
//! as the rule source. Free payload variables stay distinct symbolic atoms.

use crate::{Generated, generate};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term<'a> {
    tag: &'a str,
    fields: Vec<&'a str>,
}

fn term(text: &str) -> Result<Term<'_>, String> {
    let (tag, args) = text
        .strip_suffix('}')
        .and_then(|s| s.split_once('{'))
        .ok_or("expected constructor")?;
    Ok(Term {
        tag,
        fields: args.split(", ").collect(),
    })
}

fn equation(text: &str) -> Result<(&str, &str, &str), String> {
    let (sides, ty) = text
        .trim()
        .trim_end_matches(" &")
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .and_then(|s| s.rsplit_once(" : "))
        .ok_or("expected equation")?;
    let (lhs, rhs) = sides.split_once(" == ").ok_or("missing equality")?;
    Ok((lhs, rhs, ty))
}

type Rules<'a> = BTreeMap<(&'a str, &'a str), Vec<(Term<'a>, Term<'a>)>>;

fn rules(text: &str) -> Result<Rules<'_>, String> {
    let mut rules = Rules::new();
    for line in text.lines().filter(|l| l.trim_start().starts_with('{')) {
        let (lhs, rhs, _) = equation(line)?;
        let (name, argument) = lhs
            .strip_suffix(')')
            .and_then(|s| s.split_once('('))
            .ok_or("expected unary call")?;
        let pattern = term(argument)?;
        rules
            .entry((name, pattern.tag))
            .or_default()
            .push((pattern, term(rhs)?));
    }
    Ok(rules)
}

fn apply<'a>(rules: &Rules<'a>, name: &str, q: Term<'a>) -> Result<Term<'a>, String> {
    let mut matches = Vec::new();
    for (pat, body) in rules.get(&(name, q.tag)).ok_or("missing case")? {
        if pat.fields.len() != q.fields.len() {
            return Err("wrong constructor arity".into());
        }
        let mut values = BTreeMap::from([("0n", "0n"), ("1n", "1n")]);
        let valid = pat.fields.iter().zip(&q.fields).all(|(&field, &value)| {
            if field == "0n" {
                return value == "0n";
            }
            if field.starts_with("1n+") && !value.starts_with("1n+") {
                return false;
            }
            values.insert(field, value).is_none()
        });
        if valid {
            let mut result = body.clone();
            for field in &mut result.fields {
                *field = *values.get(field).ok_or("unbound value")?;
            }
            matches.push(result);
        }
    }
    if matches.len() != 1 {
        return Err(format!("expected exactly one reduction for {name}({q:?})"));
    }
    Ok(matches.pop().unwrap())
}

fn eval<'a>(
    rules: &Rules<'a>,
    text: &'a str,
    vars: &mut BTreeSet<&'a str>,
) -> Result<Term<'a>, String> {
    if let Some((name, arg)) = text.strip_suffix(')').and_then(|s| s.split_once('(')) {
        return apply(rules, name, eval(rules, arg, vars)?);
    }
    let value = term(text)?;
    for field in &value.fields {
        if !matches!(*field, "0n" | "1n") {
            vars.insert(field.trim_start_matches("1n+"));
        }
    }
    Ok(value)
}

pub(super) fn check(g: &Generated) -> Result<(), String> {
    let defs = generate(&g.laws, "R", "Defs", &[])?.laws.replace("R.", "");
    let rules = rules(&defs)?;
    let mut names = BTreeSet::new();
    let mut proofs = g
        .proofs
        .strip_prefix("import Base\nimport ./LAWS.bend as Laws\n")
        .ok_or("missing proof imports")?;
    for block in g.laws.split("\nlaw ").skip(1) {
        let mut lines = block.trim_end().lines();
        let name = lines
            .next()
            .and_then(|s| s.strip_suffix(':'))
            .ok_or("missing law name")?;
        let (lhs, rhs, ty) = equation(lines.next_back().ok_or("missing equation")?)?;
        let args = lines
            .map(|s| {
                s.strip_prefix("  for +")
                    .and_then(|s| s.strip_suffix(": Nat"))
                    .ok_or("bad argument")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let proof = format!("\ndef Laws.{name}({}):\n  {{==}}\n", args.join(", "));
        proofs = proofs
            .strip_prefix(&proof)
            .ok_or_else(|| format!("missing proof {name}"))?;
        let mut vars = BTreeSet::new();
        let left = eval(&rules, lhs, &mut vars)?;
        let right = eval(&rules, rhs, &mut vars)?;
        let sort = match left.tag.as_bytes().first() {
            Some(b'H') => "Ring",
            Some(b'Q') => "Queue",
            _ if left.tag == "Gate" => "Gates",
            _ => return Err("bad result constructor".into()),
        };
        if !names.insert(name)
            || left != right
            || sort != ty
            || vars.len() != args.len()
            || vars != args.into_iter().collect()
        {
            return Err(format!("invalid Bend law {name}: {left:?} vs {right:?}"));
        }
    }
    if !proofs.is_empty() || names.len() != g.count || names.is_empty() {
        return Err("incomplete Bend proof catalog".into());
    }
    Ok(())
}

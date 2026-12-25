use std::collections::HashMap;

pub(super) fn abstract_divisions(query: &str) -> String {
    let widths: HashMap<&str, u32> = query.lines().filter_map(declared).collect();
    let mut out = String::with_capacity(query.len());
    let mut used = std::collections::BTreeSet::new();
    let mut rest = query;
    while let Some(at) = ["(bvudiv ", "(bvurem "]
        .iter()
        .filter_map(|h| rest.find(h).map(|k| (k, *h)))
        .min()
    {
        let (k, head) = at;
        out.push_str(&rest[..k]);
        rest = &rest[k + head.len()..];
        let ops = operands(rest);
        let w = match ops.as_slice() {
            [a, b] if !(a.starts_with("(_ bv") && b.starts_with("(_ bv")) => {
                width(a, &widths).or_else(|| width(b, &widths))
            }
            _ => None,
        };
        match w {
            Some(w) => {
                let f = if head == "(bvudiv " { "q" } else { "r" };
                out.push_str(&format!("(div_{f}{w} "));
                used.insert((f, w));
            }
            None => out.push_str(head),
        }
    }
    out.push_str(rest);
    let decls: String = used
        .iter()
        .map(|(f, w)| {
            format!("\n(declare-fun div_{f}{w} ((_ BitVec {w}) (_ BitVec {w})) (_ BitVec {w}))")
        })
        .collect();
    let mut q = String::with_capacity(out.len() + decls.len());
    for line in out.split_inclusive('\n') {
        match line.starts_with("(set-logic ") {
            true => q.push_str(&format!("{}{decls}\n", line.trim_end())),
            false => q.push_str(line),
        }
    }
    q
}

fn declared(line: &str) -> Option<(&str, u32)> {
    let rest = ["(declare-const ", "(declare-fun ", "(define-fun "]
        .iter()
        .find_map(|h| line.strip_prefix(h))?;
    let (name, rest) = rest.split_once(' ')?;
    let rest = rest.strip_prefix("() ").unwrap_or(rest);
    let w = rest
        .strip_prefix("(_ BitVec ")?
        .split(')')
        .next()?
        .parse()
        .ok()?;
    Some((name, w))
}

fn operands(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while out.len() < 2 && !rest.starts_with(')') && !rest.is_empty() {
        let end = term_end(rest);
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    out
}

fn term_end(text: &str) -> usize {
    if !text.starts_with('(') {
        return text.find([' ', ')', '\n']).unwrap_or(text.len());
    }
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn width(t: &str, widths: &HashMap<&str, u32>) -> Option<u32> {
    if let Some(r) = t.strip_prefix("(_ bv") {
        return r.split_once(' ')?.1.strip_suffix(')')?.parse().ok();
    }
    if !t.starts_with('(') {
        return widths.get(t).copied();
    }
    let inner = &t[1..t.len() - 1];
    if let Some(r) = inner.strip_prefix("(_ extract ") {
        let (hi, r) = r.split_once(' ')?;
        let lo = r.split(')').next()?;
        return Some(hi.parse::<u32>().ok()? - lo.parse::<u32>().ok()? + 1);
    }
    for ext in ["(_ zero_extend ", "(_ sign_extend "] {
        if let Some(r) = inner.strip_prefix(ext) {
            let (k, r) = r.split_once(')')?;
            let x = operands(r);
            return Some(k.parse::<u32>().ok()? + width(x.first()?, widths)?);
        }
    }
    let head = term_end(inner);
    let ops = operands(&inner[head..]);
    match &inner[..head] {
        "ite" => width(ops.get(1)?, widths),
        "bvadd" | "bvsub" | "bvmul" | "bvand" | "bvor" | "bvxor" | "bvnot" | "bvneg" | "bvshl"
        | "bvlshr" | "bvashr" | "bvudiv" | "bvurem" => width(ops.first()?, widths),
        _ => None,
    }
}

use recant_mir::ir::Module;
use recant_mir::lower;
use std::collections::{BTreeMap, BTreeSet};

pub fn lowered(src: &str) -> Module {
    lower::lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

type Res<T> = Result<T, &'static str>;
const WS: [char; 4] = [' ', '\t', '\n', '\r'];

#[derive(Debug, Clone)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(Vec<(String, Val)>),
}

fn jdigits(s: &mut &str) -> Res<()> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| *s = &s[n..]).ok_or("digit")
}

fn jhex4(s: &mut &str) -> Res<u16> {
    let h = s
        .get(..4)
        .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("u")?;
    *s = &s[4..];
    u16::from_str_radix(h, 16).map_err(|_| "u")
}

fn jstr(s: &mut &str) -> Res<String> {
    *s = s.strip_prefix('"').ok_or("quote")?;
    let mut out = String::new();
    while let Some(ch) = s.chars().next() {
        *s = &s[ch.len_utf8()..];
        match ch {
            '"' => return Ok(out),
            '\0'..='\x1f' => return Err("ctrl"),
            '\\' => {
                let e = s.chars().next().ok_or("eof")?;
                *s = &s[e.len_utf8()..];
                if let Some(i) = "\"\\/bfnrt".find(e) {
                    out.push(b"\"\\/\x08\x0c\n\r\t"[i] as char);
                } else if e == 'u' {
                    let hi = jhex4(s)?;
                    let cp = if (0xD800..=0xDBFF).contains(&hi) {
                        *s = s.strip_prefix("\\u").ok_or("sur")?;
                        let lo = jhex4(s)?;
                        if !(0xDC00..=0xDFFF).contains(&lo) {
                            return Err("sur");
                        }
                        0x10000 + ((u32::from(hi) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
                    } else {
                        u32::from(hi)
                    };
                    out.push(char::from_u32(cp).ok_or("sur")?);
                } else {
                    return Err("esc");
                }
            }
            _ => out.push(ch),
        }
    }
    Err("eof")
}

fn jseq(s: &mut &str, end: char, mut f: impl FnMut(&mut &str) -> Res<()>) -> Res<()> {
    *s = s.trim_start_matches(WS);
    if let Some(r) = s.strip_prefix(end) {
        *s = r;
        return Ok(());
    }
    loop {
        *s = s.trim_start_matches(WS);
        f(s)?;
        *s = s.trim_start_matches(WS);
        if let Some(r) = s.strip_prefix(',') {
            *s = r;
        } else {
            *s = s.strip_prefix(end).ok_or("delim")?;
            return Ok(());
        }
    }
}

fn jval(s: &mut &str) -> Res<Val> {
    *s = s.trim_start_matches(WS);
    if let Some(r) = s.strip_prefix('{') {
        *s = r;
        let (mut entries, mut seen) = (Vec::new(), BTreeSet::new());
        jseq(s, '}', |s| {
            let k = jstr(s)?;
            if !seen.insert(k.clone()) {
                return Err("dup");
            }
            *s = s.trim_start_matches(WS).strip_prefix(':').ok_or(":")?;
            entries.push((k, jval(s)?));
            Ok(())
        })?;
        return Ok(Val::Obj(entries));
    }
    if let Some(r) = s.strip_prefix('[') {
        *s = r;
        let mut items = Vec::new();
        jseq(s, ']', |s| {
            items.push(jval(s)?);
            Ok(())
        })?;
        return Ok(Val::Arr(items));
    }
    if s.starts_with('"') {
        return jstr(s).map(Val::Str);
    }
    for (lit, out) in [
        ("true", Val::Bool(true)),
        ("false", Val::Bool(false)),
        ("null", Val::Null),
    ] {
        if let Some(r) = s.strip_prefix(lit) {
            *s = r;
            return Ok(out);
        }
    }
    let orig = *s;
    *s = s.strip_prefix('-').unwrap_or(s);
    if let Some(r) = s.strip_prefix('0') {
        *s = r;
    } else {
        jdigits(s)?;
    }
    if let Some(r) = s.strip_prefix('.') {
        *s = r;
        jdigits(s)?;
    }
    if let Some(r) = s.strip_prefix(['e', 'E']) {
        *s = r.strip_prefix(['+', '-']).unwrap_or(r);
        jdigits(s)?;
    }
    let n: f64 = orig[..orig.len() - s.len()].parse().map_err(|_| "num")?;
    n.is_finite().then_some(Val::Num(n)).ok_or("inf")
}

fn parse_json(mut src: &str) -> Res<Val> {
    let v = jval(&mut src)?;
    src.trim_start_matches(WS)
        .is_empty()
        .then_some(v)
        .ok_or("tail")
}

fn val_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Arr(x), Val::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(l, r)| val_eq(l, r))
        }
        (Val::Obj(x), Val::Obj(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| {
                    y.iter()
                        .find(|(yk, _)| yk == k)
                        .is_some_and(|(_, yv)| val_eq(v, yv))
                })
        }
        _ => false,
    }
}

fn check_sorted_rec(v: &Val) {
    match v {
        Val::Obj(entries) => {
            assert!(entries.windows(2).all(|w| w[0].0 <= w[1].0));
            entries.iter().for_each(|(_, c)| check_sorted_rec(c));
        }
        Val::Arr(items) => items.iter().for_each(check_sorted_rec),
        _ => {}
    }
}

fn ident_end(s: &str) -> usize {
    s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len())
}

fn scan_top(s: &str, needle: Option<&str>, pair: Option<(u8, u8)>) -> Option<usize> {
    let (b, mut depth, mut quote, mut i) = (s.as_bytes(), 0usize, 0u8, 0usize);
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == quote {
                quote = 0;
            }
        } else if c == b'\'' || c == b'"' {
            quote = c;
        } else if let Some((open, close)) = pair {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        } else if matches!(c, b'(' | b'[' | b'{') {
            depth += 1;
        } else if matches!(c, b')' | b']' | b'}') {
            depth = depth.checked_sub(1).expect("balanced");
        } else if depth == 0 && b[i..].starts_with(needle.unwrap().as_bytes()) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_top(s: &str, needle: &str) -> Option<usize> {
    scan_top(s, Some(needle), None)
}

fn match_close(s: &str, open: u8, close: u8) -> usize {
    scan_top(s, None, Some((open, close))).unwrap_or_else(|| panic!("unclosed in {s}"))
}

fn split_top<'a>(mut rest: &'a str, sep: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    while let Some(at) = find_top(rest, sep) {
        out.push(&rest[..at]);
        rest = &rest[at + sep.len()..];
    }
    out.push(rest);
    out
}

fn as_arr(v: Val) -> Vec<Val> {
    match v {
        Val::Arr(items) => items,
        other => panic!("expected list, got {other:?}"),
    }
}

fn eval_for<T>(
    inner: &str,
    env: &BTreeMap<String, Val>,
    f: impl Fn(&str, &BTreeMap<String, Val>) -> T,
) -> Vec<T> {
    let for_at = find_top(inner, " for ").expect("for");
    let (body, rest) = (inner[..for_at].trim(), &inner[for_at + 5..]);
    let in_at = find_top(rest, " in ").expect("in");
    let var = rest[..in_at].trim();
    as_arr(eval_expr(&rest[in_at + 4..], env))
        .into_iter()
        .map(|item| {
            let mut sub = env.clone();
            sub.insert(var.to_owned(), item);
            f(body, &sub)
        })
        .collect()
}

fn parse_py_str(s: &str) -> (String, usize) {
    let (b, q, mut out, mut i) = (s.as_bytes(), s.as_bytes()[0], String::new(), 1);
    while i < b.len() {
        let c = b[i];
        if c == q {
            return (out, i + 1);
        }
        if c == b'\\' {
            let e = b[i + 1];
            i += 2;
            if let Some(pos) = b"\\\"'nrt".iter().position(|&k| k == e) {
                out.push(b"\\\"'\n\r\t"[pos] as char);
            } else if e == b'x' {
                out.push(u8::from_str_radix(&s[i..i + 2], 16).expect("hex") as char);
                i += 2;
            } else {
                panic!("unsupported escape \\{}", e as char);
            }
        } else {
            let ch = s[i..].chars().next().expect("utf8");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    panic!("unterminated py string: {s}");
}

fn eval_call(name: &str, args: &str, env: &BTreeMap<String, Val>) -> Val {
    match name {
        "len" => match eval_expr(args, env) {
            Val::Arr(a) => Val::Num(a.len() as f64),
            Val::Obj(o) => Val::Num(o.len() as f64),
            Val::Str(t) => Val::Num(t.chars().count() as f64),
            other => panic!("len({other:?})"),
        },
        "list" | "sorted" => {
            let Val::Obj(o) = eval_expr(args, env) else {
                panic!("{name}({args})");
            };
            let mut ks: Vec<String> = o.into_iter().map(|(k, _)| k).collect();
            if name == "sorted" {
                ks.sort();
            }
            Val::Arr(ks.into_iter().map(Val::Str).collect())
        }
        "range" => {
            let Val::Num(n) = eval_expr(args, env) else {
                panic!("range({args})");
            };
            Val::Arr((0..n as usize).map(|x| Val::Num(x as f64)).collect())
        }
        "map" => {
            let parts = split_top(args, ",");
            assert_eq!((parts.len(), parts[0].trim()), (2, "chr"));
            let out = as_arr(eval_expr(parts[1], env))
                .into_iter()
                .map(|v| match v {
                    Val::Num(n) => Val::Str(char::from_u32(n as u32).unwrap().to_string()),
                    other => panic!("chr({other:?})"),
                });
            Val::Arr(out.collect())
        }
        other => panic!("unsupported call {other}({args})"),
    }
}

fn eval_expr(raw: &str, env: &BTreeMap<String, Val>) -> Val {
    let s = raw.trim();
    let b = s.as_bytes();
    let (mut val, mut i) = match b[0] {
        b'\'' | b'"' => {
            let (st, end) = parse_py_str(s);
            (Val::Str(st), end)
        }
        b'[' => {
            let end = match_close(s, b'[', b']');
            let inner = s[1..end].trim();
            let v = if inner.is_empty() {
                Val::Arr(Vec::new())
            } else if find_top(inner, " for ").is_some() {
                Val::Arr(eval_for(inner, env, eval_expr))
            } else {
                let mut out = Vec::new();
                for p in split_top(inner, ",").into_iter().map(str::trim) {
                    if let Some(spread) = p.strip_prefix('*') {
                        out.extend(as_arr(eval_expr(spread, env)));
                    } else if !p.is_empty() {
                        out.push(eval_expr(p, env));
                    }
                }
                Val::Arr(out)
            };
            (v, end + 1)
        }
        b'{' => {
            let end = match_close(s, b'{', b'}');
            let mut entries = Vec::new();
            for p in split_top(s[1..end].trim(), ",").into_iter().map(str::trim) {
                if !p.is_empty() {
                    let colon = find_top(p, ":").expect("dict colon");
                    let Val::Str(k) = eval_expr(&p[..colon], env) else {
                        panic!("dict key");
                    };
                    entries.push((k, eval_expr(&p[colon + 1..], env)));
                }
            }
            (Val::Obj(entries), end + 1)
        }
        b'-' | b'0'..=b'9' => {
            let k = s[1..]
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .map_or(s.len(), |n| n + 1);
            (Val::Num(s[..k].parse().expect("py num")), k)
        }
        _ => {
            let k = ident_end(s);
            if s[k..].starts_with('(') {
                let end = k + match_close(&s[k..], b'(', b')');
                (eval_call(&s[..k], s[k + 1..end].trim(), env), end + 1)
            } else {
                let v = match &s[..k] {
                    "None" => Val::Null,
                    "True" => Val::Bool(true),
                    "False" => Val::Bool(false),
                    name => env[name].clone(),
                };
                (v, k)
            }
        }
    };
    while i < b.len() {
        match b[i] {
            b'[' => {
                let end = i + match_close(&s[i..], b'[', b']');
                val = match (val, eval_expr(&s[i + 1..end], env)) {
                    (Val::Obj(o), Val::Str(k)) => o
                        .into_iter()
                        .find(|(ek, _)| ek == &k)
                        .map(|(_, v)| v)
                        .unwrap_or_else(|| panic!("missing JSON key {k:?}")),
                    (Val::Arr(mut a), Val::Num(n)) => a.swap_remove(n as usize),
                    (v, idx) => panic!("bad index {idx:?} into {v:?}"),
                };
                i = end + 1;
            }
            b'.' => {
                let rest = &s[i + 1..];
                let k = ident_end(rest);
                let p = i + 1 + k;
                let end = p + match_close(&s[p..], b'(', b')');
                let args = s[p + 1..end].trim();
                val = match &rest[..k] {
                    "values" => match val {
                        Val::Obj(o) => Val::Arr(o.into_iter().map(|(_, v)| v).collect()),
                        other => panic!("values() on {other:?}"),
                    },
                    "endswith" => match (val, eval_expr(args, env)) {
                        (Val::Str(h), Val::Str(suf)) => Val::Bool(h.ends_with(&suf)),
                        _ => panic!("endswith({args})"),
                    },
                    "join" => match (val, eval_expr(args, env)) {
                        (Val::Str(sep), Val::Arr(items)) => {
                            let parts: Vec<String> = items
                                .into_iter()
                                .map(|v| match v {
                                    Val::Str(t) => t,
                                    other => panic!("join item {other:?}"),
                                })
                                .collect();
                            Val::Str(parts.join(&sep))
                        }
                        _ => panic!("join({args})"),
                    },
                    other => panic!("unsupported method .{other}({args})"),
                };
                i = end + 1;
            }
            _ => panic!("unexpected trailing {:?} in {s:?}", &s[i..]),
        }
    }
    val
}

fn eval_clause(clause: &str, env: &BTreeMap<String, Val>) -> bool {
    let c = clause.trim();
    if let Some(inner) = c.strip_prefix("all(").and_then(|r| r.strip_suffix(')')) {
        return eval_for(inner, env, eval_clause).into_iter().all(|b| b);
    }
    if let Some(at) = find_top(c, " == ") {
        return val_eq(&eval_expr(&c[..at], env), &eval_expr(&c[at + 4..], env));
    }
    if let Some(at) = find_top(c, " >= ") {
        let (Val::Num(a), Val::Num(b)) = (eval_expr(&c[..at], env), eval_expr(&c[at + 4..], env))
        else {
            panic!("non-numeric >= in {c}");
        };
        return a >= b;
    }
    if let Some(at) = find_top(c, " is ") {
        let lhs = eval_expr(&c[..at], env);
        return match c[at + 4..].trim() {
            "True" => matches!(lhs, Val::Bool(true)),
            "False" => matches!(lhs, Val::Bool(false)),
            "None" => matches!(lhs, Val::Null),
            other => panic!("unsupported `is {other}` in {c}"),
        };
    }
    matches!(eval_expr(c, env), Val::Bool(true))
}

fn run_assert(expr: &str, env: &BTreeMap<String, Val>, json: &str) {
    for clause in split_top(expr, " and ") {
        assert!(eval_clause(clause, env), "failed: `{clause}`\njson: {json}");
    }
}

pub fn assert_strict_rfc8259(json: &str, py_assertions: &str) {
    let doc = parse_json(json).unwrap_or_else(|e| panic!("RFC 8259 failed: {e}\njson: {json}"));
    let mut env = BTreeMap::from([("doc".to_string(), doc)]);
    let lines: Vec<&str> = py_assertions.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        i += 1;
        if line.is_empty() {
            continue;
        }
        if line == "def check_sorted(x):" {
            while lines.get(i).is_some_and(|l| l.starts_with(' ')) {
                i += 1;
            }
        } else if line == "check_sorted(doc)" {
            check_sorted_rec(&env["doc"]);
        } else if let Some(rest) = line.strip_prefix("for ").and_then(|r| r.strip_suffix(':')) {
            let (var, iter_expr) = rest.split_once(" in ").expect("for .. in");
            let mut body = Vec::new();
            while lines.get(i).is_some_and(|l| l.starts_with(' ')) {
                body.push(lines[i].trim());
                i += 1;
            }
            for item in as_arr(eval_expr(iter_expr, &env)) {
                let mut sub = env.clone();
                sub.insert(var.trim().to_owned(), item);
                for stmt in &body {
                    run_assert(stmt.strip_prefix("assert ").expect("assert"), &sub, json);
                }
            }
        } else if let Some(expr) = line.strip_prefix("assert ") {
            run_assert(expr, &env, json);
        } else if let Some((var, rhs)) = line.split_once(" = ") {
            env.insert(var.trim().to_owned(), eval_expr(rhs, &env));
        } else {
            panic!("unsupported assertion statement: {line}");
        }
    }
}

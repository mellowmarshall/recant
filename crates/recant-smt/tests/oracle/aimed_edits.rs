//! Aimed-edit generators for #577's kept oracle (`oracle/aimed.rs`):
//! line classification plus semantic single-production edits for `define`,
//! `memcpy`, `alloca`, and `insertvalue` (companion module
//! `aimed_body.rs` and `aimed_known.rs` covers `debug`, `panic`, and module lines).

/// An edit: its kind and the new text of the line (and, for a dropped
/// following line, `drop_next`).
pub struct Ed {
    pub kind: String,
    pub text: String,
    pub drop_next: bool,
}

pub fn ed(kind: &str, text: String) -> Ed {
    Ed {
        kind: kind.to_string(),
        text,
        drop_next: false,
    }
}

/// A line's production, by its leading words (a mirror of the gates'
/// production names; the gates themselves decide what they take).
pub fn production(l: &str) -> &'static str {
    let t = l.trim_start();
    let ind = l.starts_with(' ');
    if !ind {
        if l.starts_with("define ") {
            return "define";
        }
        if l == "}" {
            return "end";
        }
        if l.is_empty() {
            return "blank";
        }
        if l.split(' ').next().is_some_and(|w| w.ends_with(':')) {
            return "label";
        }
        if l.starts_with("declare ") {
            return "m:declare";
        }
        if l.starts_with("attributes ") {
            return "m:attributes";
        }
        if l.starts_with('@') {
            return "m:global";
        }
        if l.starts_with("target datalayout") {
            return "m:datalayout";
        }
        if l.starts_with('!') {
            return "m:meta";
        }
        return "?top";
    }
    if t.starts_with("#dbg_") {
        return "debug";
    }
    let op = match t.split_once(" = ") {
        Some((_, r)) => r,
        None => t,
    };
    let w0 = op.split(' ').next().unwrap_or("");
    match w0 {
        "add" | "sub" | "mul" | "shl" | "lshr" | "ashr" | "udiv" | "sdiv" | "urem" | "srem"
        | "and" | "or" | "xor" => "binary",
        "icmp" => "icmp",
        "select" => "select",
        "zext" | "sext" | "trunc" => "cast",
        "phi" => "phi",
        "load" => "load",
        "store" => "store",
        "getelementptr" => "getelementptr",
        "alloca" => "alloca",
        "insertvalue" => "insertvalue",
        "br" => "br",
        "ret" => "ret",
        "unreachable" => "unreachable",
        _ if op.contains("@llvm.lifetime") => "lifetime",
        _ if op.contains("@llvm.memcpy") => "memcpy",
        _ if op.contains("@llvm.assume") => "assume",
        _ if op.contains("noalias.scope.decl") => "scope",
        _ if t.contains(" = ") && op.contains("@llvm.") => "intrinsic",
        _ if op.starts_with("tail call void @") => "panic",
        _ => "?body",
    }
}

/// `s` split at depth-0 occurrences of `sep` (parentheses, brackets,
/// braces and quotes nest).
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let (mut out, mut cur, mut d, mut q) = (Vec::new(), String::new(), 0i32, false);
    for c in s.chars() {
        match c {
            '"' => q = !q,
            '(' | '[' | '{' if !q => d += 1,
            ')' | ']' | '}' if !q => d -= 1,
            _ => {}
        }
        if c == sep && d == 0 && !q {
            out.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
    }
    out.push(cur);
    out
}

/// The parenthesis matching the `(` at `open`.
pub fn close_of(s: &str, open: usize) -> usize {
    let mut d = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 {
                    return open + i;
                }
            }
            _ => {}
        }
    }
    s.len()
}

/// Every number in `s` (digits, maybe after `-`): its byte span.
fn numbers(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if b[i].is_ascii_digit() && start_ok {
            let s0 = if i > 0 && b[i - 1] == b'-' { i - 1 } else { i };
            let mut e = i;
            while e < b.len() && b[e].is_ascii_digit() {
                e += 1;
            }
            out.push((s0, e));
            i = e;
        } else {
            i += 1;
        }
    }
    out
}

/// Variants of an attribute item with an operand: each number +1, a
/// range made empty, the range's type changed.
fn arg_changes(item: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let name = item.split('(').next().unwrap_or("");
    for (k, (s, e)) in numbers(item).into_iter().enumerate() {
        if item[..s].ends_with('i') {
            continue;
        }
        let v: i128 = item[s..e].parse().unwrap_or(0);
        out.push((
            format!("{name}:num{k}+1"),
            format!("{}{}{}", &item[..s], v + 1, &item[e..]),
        ));
        if name == "align" || name == "dereferenceable" || name == "sret" {
            out.push((
                format!("{name}:num{k}*2"),
                format!("{}{}{}", &item[..s], v * 2, &item[e..]),
            ));
        }
    }
    if let Some(r) = item.strip_prefix("range(") {
        let ty = r.split(' ').next().unwrap_or("");
        for other in ["i8", "i16", "i32", "i64"] {
            if other != ty {
                out.push((format!("range:type->{other}"), item.replacen(ty, other, 1)));
            }
        }
        let inner = &r[ty.len() + 1..r.len() - 1];
        if let Some((lo, _)) = inner.split_once(", ") {
            out.push(("range:lo=hi".to_string(), format!("range({ty} {lo}, {lo})")));
        }
    }
    if item == "captures(none)" {
        out.push(("captures:none->address".into(), "captures(address)".into()));
        out.push(("captures:none->ret".into(), "captures(ret: address)".into()));
    }
    if item == "captures(address)" {
        out.push(("captures:address->none".into(), "captures(none)".into()));
    }
    out
}

const FOREIGN_PARAM: [&str; 9] = [
    "nounwind",
    "noreturn",
    "inreg",
    "returned",
    "zeroext",
    "signext",
    "nocapture",
    "byval(i32)",
    "align 3",
];

fn kind_of(w: &str) -> &str {
    if w.starts_with('#') {
        "#N"
    } else if w.starts_with('!') {
        "!meta"
    } else {
        w
    }
}

/// Every `old` -> `new` replacement at each occurrence in turn.
pub(super) fn each_occurrence(l: &str, old: &str, new: &str, kind: &str, out: &mut Vec<Ed>) {
    let hits: Vec<usize> = l.match_indices(old).map(|(i, _)| i).collect();
    for (k, i) in hits.iter().enumerate() {
        let t = format!("{}{new}{}", &l[..*i], &l[i + old.len()..]);
        let kind = if hits.len() > 1 {
            format!("{kind} #{k}")
        } else {
            kind.to_string()
        };
        out.push(ed(&kind, t));
    }
}

/// `align N` occurrences: doubled, halved, 3, dropped.
pub fn aligns(l: &str, out: &mut Vec<Ed>, with_comma: bool) {
    let b = l.as_bytes();
    let hits: Vec<usize> = l.match_indices("align ").map(|(i, _)| i).collect();
    for (k, i) in hits.into_iter().enumerate() {
        let s = i + 6;
        let mut e = s;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        let a: u64 = l[s..e].parse().unwrap_or(1);
        for (kind, v) in [
            ("align*2", a * 2),
            ("align:3", 3),
            ("align/2", (a / 2).max(1)),
        ] {
            if v != a {
                out.push(ed(
                    &format!("{kind} #{k}"),
                    format!("{}{v}{}", &l[..s], &l[e..]),
                ));
            }
        }
        let from = if with_comma && l[..i].ends_with(", ") {
            i - 2
        } else {
            i
        };
        let to = if !with_comma && l[e..].starts_with(' ') {
            e + 1
        } else {
            e
        };
        out.push(ed(
            &format!("align:drop #{k}"),
            format!("{}{}", &l[..from], &l[to..]),
        ));
    }
}

/// The aimed edits of a `define` line (`groups`: the module's group numbers).
pub fn define(l: &str, groups: &[String]) -> Vec<Ed> {
    let mut out = Vec::new();
    let at = l.find(" @").expect("@") + 1;
    let open = at + l[at..].find('(').expect("(");
    let close = close_of(l, open);
    let (head, params, tail) = (&l[..at], &l[open + 1..close], &l[close + 1..]);
    let sym = &l[at..open];
    let rebuild = |h: &str, ps: &[String], t: &str| format!("{h}{sym}({}){t}", ps.join(", "));
    let ps: Vec<String> = if params.is_empty() {
        Vec::new()
    } else {
        split_top(params, ',')
            .into_iter()
            .map(|p| p.trim().to_string())
            .collect()
    };
    for (pi, p) in ps.iter().enumerate() {
        let items = split_top(p, ' ');
        let n = items.len();
        let set = |v: Vec<String>| {
            let mut np = ps.clone();
            np[pi] = v.join(" ");
            rebuild(head, &np, tail)
        };
        for (k, it) in items[1..n - 1].iter().enumerate().map(|(i, x)| (i + 1, x)) {
            let an = it.split('(').next().unwrap_or("");
            let an = an.split(' ').next().unwrap_or(an);
            let mut v = items.clone();
            v.remove(k);
            if an == "align" && k + 1 < n - 1 {
                v.remove(k);
            }
            if an.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            out.push(ed(&format!("param:drop {an}"), set(v)));
            let mut v = items.clone();
            v.insert(k, it.clone());
            out.push(ed(&format!("param:double {an}"), set(v)));
            let mut v = items.clone();
            let moved = v.remove(k);
            v.push(moved);
            out.push(ed(&format!("param:move {an} after name"), set(v)));
            for (kind, new) in arg_changes(it) {
                let mut v = items.clone();
                v[k] = new;
                out.push(ed(&format!("param:arg {kind}"), set(v)));
            }
            if an == "align" && k + 1 < n - 1 {
                let a: u64 = items[k + 1].parse().unwrap_or(1);
                for (kind, x) in [("align*2", a * 2), ("align:3", 3)] {
                    let mut v = items.clone();
                    v[k + 1] = x.to_string();
                    out.push(ed(&format!("param:arg {kind}"), set(v)));
                }
            }
        }
        for f in FOREIGN_PARAM {
            let mut v = items.clone();
            v.insert(n - 1, f.to_string());
            out.push(ed(&format!("param:add {f}"), set(v)));
        }
        let ty = &items[0];
        for other in ["i8", "i32", "i64", "ptr"] {
            if other != ty {
                let mut v = items.clone();
                v[0] = other.to_string();
                out.push(ed(&format!("param:type {ty}->{other}"), set(v)));
            }
        }
        let mut v = ps.clone();
        v.remove(pi);
        out.push(ed("param:drop parameter", rebuild(head, &v, tail)));
    }
    let hs: Vec<String> = split_top(head.trim_end(), ' ');
    for k in 1..hs.len() {
        let mut v = hs.clone();
        v.remove(k);
        let w = hs[k].split('(').next().unwrap_or("");
        out.push(ed(
            &format!("head:drop {w}"),
            rebuild(&(v.join(" ") + " "), &ps, tail),
        ));
        for (kind, new) in arg_changes(&hs[k]) {
            let mut v = hs.clone();
            v[k] = new;
            out.push(ed(
                &format!("result:arg {kind}"),
                rebuild(&(v.join(" ") + " "), &ps, tail),
            ));
        }
    }
    let last = hs.last().cloned().unwrap_or_default();
    let swap_head = |from: &str, to: &str| head.replacen(from, to, 1);
    for (kind, from, to) in [
        ("linkage:internal->private", "internal ", "private "),
        ("linkage:fastcc->ccc", "fastcc ", "ccc "),
        ("linkage:fastcc->coldcc", "fastcc ", "coldcc "),
        ("linkage:dso_local->internal", "dso_local ", "internal "),
        (
            "linkage:dso_local->dso_preemptable",
            "dso_local ",
            "dso_preemptable ",
        ),
    ] {
        if head.contains(from) {
            out.push(ed(kind, rebuild(&swap_head(from, to), &ps, tail)));
        }
    }
    out.push(ed(
        "linkage:add dso_local",
        rebuild(&head.replacen("define ", "define dso_local ", 1), &ps, tail),
    ));
    if last.starts_with('i') {
        for other in ["i8", "i16", "i32", "i64"] {
            if other != last {
                let h = format!("{}{other} ", &head[..head.trim_end().len() - last.len()]);
                out.push(ed(
                    &format!("result:type {last}->{other}"),
                    rebuild(&h, &ps, tail),
                ));
            }
        }
        for add in ["noundef", "zeroext", "signext", "noalias"] {
            let h = format!(
                "{}{add} {last} ",
                &head[..head.trim_end().len() - last.len()]
            );
            out.push(ed(&format!("result:add {add}"), rebuild(&h, &ps, tail)));
        }
    }
    let ts: Vec<String> = tail.split(' ').map(str::to_string).collect();
    for k in 0..ts.len() {
        let w = ts[k].as_str();
        if w.is_empty() || w == "{" {
            continue;
        }
        let mut v = ts.clone();
        v.remove(k);
        out.push(ed(
            &format!("tail:drop {}", kind_of(w)),
            rebuild(head, &ps, &v.join(" ")),
        ));
    }
    if tail.contains(" unnamed_addr") {
        out.push(ed(
            "tail:unnamed_addr->local_unnamed_addr",
            rebuild(
                head,
                &ps,
                &tail.replacen(" unnamed_addr", " local_unnamed_addr", 1),
            ),
        ));
    }
    if let Some(g) = ts.iter().find(|w| w.starts_with('#')) {
        out.push(ed(
            "tail:group->missing",
            rebuild(head, &ps, &tail.replacen(g.as_str(), "#99999999", 1)),
        ));
        if let Some(o) = groups.iter().find(|x| *x != g) {
            out.push(ed(
                "tail:group->another existing",
                rebuild(head, &ps, &tail.replacen(g.as_str(), o, 1)),
            ));
        }
        out.push(ed(
            "tail:group doubled",
            rebuild(
                head,
                &ps,
                &tail.replacen(g.as_str(), &format!("{g} {g}"), 1),
            ),
        ));
        out.push(ed(
            "tail:add noreturn before group",
            rebuild(
                head,
                &ps,
                &tail.replacen(g.as_str(), &format!("noreturn {g}"), 1),
            ),
        ));
    }
    if let Some(p) = tail.find("!guid !") {
        out.push(ed(
            "tail:guid->missing",
            rebuild(head, &ps, &format!("{}!guid !99999999 {{", &tail[..p])),
        ));
        out.push(ed(
            "tail:dbg->missing",
            rebuild(
                head,
                &ps,
                &format!("{}!dbg !99999999 {}", &tail[..p], &tail[p..]),
            ),
        ));
    }
    if tail.contains("personality ptr @rust_eh_personality") {
        out.push(ed(
            "tail:personality->another global",
            rebuild(
                head,
                &ps,
                &tail.replace("@rust_eh_personality", "@zz_missing_pers"),
            ),
        ));
    }
    out
}

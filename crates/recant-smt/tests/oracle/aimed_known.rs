//! Module-line aimed-edit generator plus known deferred-issue (`B3`–`B6`)
//! and no-op `D` tables for #577's kept oracle (`oracle/aimed.rs`).

use super::aimed_edits::{Ed, aligns, close_of, ed, split_top};

/// The aimed edits of a module line the functions depend on.
pub fn module_line(l: &str, groups: &[String]) -> Vec<Ed> {
    let mut out = Vec::new();
    if let Some(rest) = l.strip_prefix("attributes ") {
        let (g, body) = rest.split_once(" = ").expect("=");
        let inner = body.trim_start_matches("{ ").trim_end_matches(" }");
        let words = split_top(inner, ' ');
        let set = |w: &[String]| format!("attributes {g} = {{ {} }}", w.join(" "));
        for k in 0..words.len() {
            let mut w = words.clone();
            w.remove(k);
            let name = words[k].split('=').next().unwrap_or("");
            out.push(ed(&format!("group:drop {name}"), set(&w)));
            let mut w = words.clone();
            w.insert(k, words[k].clone());
            out.push(ed(&format!("group:double {name}"), set(&w)));
        }
        for add in [
            "nounwind",
            "willreturn",
            "memory(none)",
            "returns_twice",
            "alwaysinline",
            "\"foo\"=\"bar\"",
            "noreturn",
            "align 4",
        ] {
            let mut w = words.clone();
            w.push(add.to_string());
            out.push(ed(&format!("group:add {add}"), set(&w)));
        }
        out.push(ed("group:empty", format!("attributes {g} = {{ }}")));
        for (k, w) in words.iter().enumerate() {
            if let Some((key, _)) = w.split_once('=') {
                let mut v = words.clone();
                v[k] = format!("{key}=\"zz\"");
                out.push(ed(&format!("group:value of {key}"), set(&v)));
            }
        }
        return out;
    }
    if l.starts_with("declare ") {
        let at = l.find('@').expect("@");
        let open = at + l[at..].find('(').expect("(");
        let close = close_of(l, open);
        let ps: Vec<String> = if open + 1 == close {
            Vec::new()
        } else {
            split_top(&l[open + 1..close], ',')
                .iter()
                .map(|p| p.trim().to_string())
                .collect()
        };
        let tail = &l[close + 1..];
        let rebuild =
            |h: &str, p: &[String], t: &str| format!("{h}{}({}){t}", &l[at..open], p.join(", "));
        let head = &l[..at];
        for k in 0..ps.len() {
            let mut p = ps.clone();
            p.remove(k);
            out.push(ed("declare:drop parameter", rebuild(head, &p, tail)));
            let ty = ps[k].split(' ').next().unwrap_or("");
            for other in ["i32", "i64", "ptr", "i8"] {
                if other != ty {
                    let mut p = ps.clone();
                    p[k] = format!("{other}{}", &ps[k][ty.len()..]);
                    out.push(ed(
                        &format!("declare:param type {ty}->{other}"),
                        rebuild(head, &p, tail),
                    ));
                }
            }
            for w in ["noundef", "nonnull", "noalias", "readonly"] {
                if ps[k].split(' ').any(|x| x == w) {
                    let mut p = ps.clone();
                    p[k] = ps[k].replacen(&format!(" {w}"), "", 1);
                    out.push(ed(
                        &format!("declare:param drop {w}"),
                        rebuild(head, &p, tail),
                    ));
                }
            }
        }
        let mut p = ps.clone();
        p.push("i32 noundef".into());
        out.push(ed("declare:extra parameter", rebuild(head, &p, tail)));
        out.push(ed(
            "declare:void->i32",
            rebuild(&head.replacen("void ", "i32 ", 1), &ps, tail),
        ));
        out.push(ed(
            "declare:drop unnamed_addr",
            rebuild(head, &ps, &tail.replacen(" unnamed_addr", "", 1)),
        ));
        if let Some(g) = tail.split(' ').find(|w| w.starts_with('#')) {
            out.push(ed(
                "declare:group->missing",
                rebuild(head, &ps, &tail.replacen(g, "#99999999", 1)),
            ));
            if let Some(o) = groups.iter().find(|x| x.as_str() != g) {
                out.push(ed(
                    "declare:group->another existing",
                    rebuild(head, &ps, &tail.replacen(g, o, 1)),
                ));
            }
            out.push(ed(
                "declare:group dropped",
                rebuild(head, &ps, &tail.replacen(&format!(" {g}"), "", 1)),
            ));
            out.push(ed(
                "declare:add noreturn",
                rebuild(head, &ps, &format!("{tail} noreturn")),
            ));
        }
        return out;
    }
    if l.starts_with('@') {
        let s = l.find('[').expect("[");
        let e = l[s..].find(" x ").map(|i| s + i).expect("x");
        let n: usize = l[s + 1..e].parse().unwrap_or(0);
        out.push(ed(
            "global:count+1",
            format!("{}{}{}", &l[..=s], n + 1, &l[e..]),
        ));
        out.push(ed(
            "global:count-1",
            format!("{}{}{}", &l[..=s], n.saturating_sub(1), &l[e..]),
        ));
        out.push(ed("global:elem i16", l.replacen(" x i8]", " x i16]", 1)));
        if let Some(q) = l.find("c\"") {
            let body = &l[q + 2..];
            let end = body.find('"').expect("\"");
            let first_len = if body.starts_with('\\') { 3 } else { 1 };
            if end >= first_len {
                let first = &body[..first_len];
                let newb = if first == "\\01" { "\\02" } else { "\\01" };
                out.push(ed(
                    "global:first byte changed",
                    format!("{}{newb}{}", &l[..q + 2], &body[first_len..]),
                ));
                let short = format!("{}{}{}", &l[..q + 2], &body[first_len..], "");
                let short = format!("{}{}{}", &short[..=s], n.saturating_sub(1), &short[e..]);
                out.push(ed("global:one byte fewer (consistent)", short));
            }
            out.push(ed(
                "global:string->zeroinitializer",
                format!("{}zeroinitializer{}", &l[..q], &body[end + 1..]),
            ));
        }
        for (kind, from, to) in [
            ("global:constant->global", " constant ", " global "),
            ("global:private->internal", "private ", "internal "),
            ("global:unnamed_addr dropped", "unnamed_addr ", ""),
        ] {
            if l.contains(from) {
                out.push(ed(kind, l.replacen(from, to, 1)));
            }
        }
        aligns(l, &mut out, true);
        return out;
    }
    out
}

/// Deferred `B` cases tracked in their own follow-up issues (`B3`, `B4`, `B5`, `B6`).
pub(super) fn known_deferred_b(prod: &str, kind: &str) -> bool {
    match prod {
        "debug" => kind == "debug:variable<->location",
        "m:declare:intrinsic" => {
            kind == "declare:drop parameter"
                || kind == "declare:extra parameter"
                || kind == "declare:void->i32"
                || kind.starts_with("declare:param type ")
        }
        "m:declare:personality" => kind == "declare:extra parameter",
        "define" => kind == "tail:group->another existing",
        "m:global:panic-argument" => {
            kind.starts_with("align:3")
                || matches!(
                    kind,
                    "global:count+1"
                        | "global:count-1"
                        | "global:elem i16"
                        | "global:one byte fewer (consistent)"
                        | "global:first byte changed"
                )
        }
        _ if prod.starts_with("m:attributes:")
            && (prod.contains("intrinsic") || prod.contains("personality")) =>
        {
            matches!(kind, "group:add align 4" | "group:empty")
        }
        _ => false,
    }
}

/// Known `D` ("another meaning, same reading") on no-op attributes/metadata/alloca tails.
pub(super) fn known_d(prod: &str, kind: &str) -> bool {
    match prod {
        "alloca" => matches!(kind, "alloca:count+1" | "alloca:count*2"),
        "define" => {
            matches!(
                kind,
                "tail:group->missing"
                    | "tail:drop #N"
                    | "tail:drop unnamed_addr"
                    | "head:drop noundef"
                    | "param:drop captures"
                    | "param:drop nofree"
                    | "param:drop noundef"
                    | "param:drop readonly"
                    | "param:drop writeonly"
                    | "param:drop dead_on_unwind"
                    | "param:drop noalias"
                    | "param:drop writable"
                    | "param:drop dereferenceable"
                    | "param:drop initializes"
                    | "param:drop zeroext"
                    | "param:drop signext"
                    | "param:drop range"
            ) || kind.starts_with("param:arg captures:")
                || kind.starts_with("param:arg dereferenceable:")
                || kind.starts_with("param:arg initializes:")
        }
        "memcpy" => matches!(
            kind,
            "memcpy:side0 deref+1"
                | "memcpy:side1 deref+1"
                | "memcpy:add tail"
                | "memcpy:drop tail"
        ),
        "panic" => {
            matches!(
                kind,
                "panic:drop argument"
                    | "panic:double argument"
                    | "panic:global argument->another"
                    | "panic:extra argument"
                    | "panic:group->missing"
                    | "panic:int argument +1"
            ) || kind.starts_with("panic:arg drop ")
        }
        "debug" => matches!(
            kind,
            "debug:loc value"
                | "debug:value->declare"
                | "debug:expr plus_uconst no operand"
                | "debug:expr fragment"
                | "debug:expr extra arg ref"
                | "debug:loc DIArgList"
                | "debug:loc type"
                | "debug:expr emptied"
                | "debug:arglist drop item"
                | "debug:arglist->first item"
        ),
        _ => false,
    }
}

//! Aimed-edit generators (body instructions and debug records) for #577's
//! kept oracle (`oracle/aimed.rs`): `memcpy`, `alloca`, `insertvalue`,
//! `debug`, and `panic`.

use super::aimed_edits::{Ed, aligns, close_of, each_occurrence, ed, split_top};

/// The aimed edits of a `memcpy` line.
pub fn memcpy(l: &str) -> Vec<Ed> {
    let mut out = Vec::new();
    let open = l.find('(').expect("(");
    let close = close_of(l, open);
    let args = split_top(&l[open + 1..close], ',');
    let args: Vec<String> = args.iter().map(|a| a.trim().to_string()).collect();
    let rebuild = |a: &[String]| format!("{}({}){}", &l[..open], a.join(", "), &l[close + 1..]);
    let len_ty = args[2].split(' ').next().unwrap_or("").to_string();
    let n: i64 = args[2]
        .split(' ')
        .nth(1)
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    for (kind, v) in [
        ("len+1", n + 1),
        ("len-1", n - 1),
        ("len:0", 0),
        ("len*2", n * 2),
    ] {
        let mut a = args.clone();
        a[2] = format!("{len_ty} {v}");
        out.push(ed(&format!("memcpy:{kind}"), rebuild(&a)));
    }
    let other = if len_ty == "i64" { "i32" } else { "i64" };
    let mut a = args.clone();
    a[2] = format!("{other} {n}");
    out.push(ed("memcpy:len type", rebuild(&a)));
    let mut a = args.clone();
    a[3] = "i1 true".into();
    out.push(ed("memcpy:i1 true", rebuild(&a)));
    let last = |s: &str| s.rsplit(' ').next().unwrap_or("").to_string();
    let (d, s) = (last(&args[0]), last(&args[1]));
    let mut a = args.clone();
    a[0] = format!("{}{s}", &args[0][..args[0].len() - d.len()]);
    a[1] = format!("{}{d}", &args[1][..args[1].len() - s.len()]);
    out.push(ed("memcpy:operands swapped", rebuild(&a)));
    let mut a = args.clone();
    a.swap(0, 1);
    out.push(ed("memcpy:sides swapped (with attributes)", rebuild(&a)));
    for side in 0..2 {
        for w in ["noundef ", "nonnull "] {
            let mut a = args.clone();
            a[side] = a[side].replacen(w, "", 1);
            out.push(ed(
                &format!("memcpy:side{side} drop {}", w.trim()),
                rebuild(&a),
            ));
        }
        let mut a = args.clone();
        a[side] = a[side].replacen("noundef ", "noalias noundef ", 1);
        out.push(ed(&format!("memcpy:side{side} add noalias"), rebuild(&a)));
        if let Some(i) = args[side].find("dereferenceable(") {
            let x = &args[side];
            let e = x[i..].find(')').map_or(x.len(), |j| i + j);
            let v: u64 = x[i + 16..e].parse().unwrap_or(0);
            for (kind, nv) in [("deref+1", v + 1), ("deref/2", v / 2)] {
                let mut a = args.clone();
                a[side] = format!("{}{nv}{}", &x[..i + 16], &x[e..]);
                out.push(ed(&format!("memcpy:side{side} {kind}"), rebuild(&a)));
            }
            let mut a = args.clone();
            a[side] = format!("{}{}", &x[..i], &x[e + 2..]);
            out.push(ed(
                &format!("memcpy:side{side} drop dereferenceable"),
                rebuild(&a),
            ));
        }
        let mut sub = Vec::new();
        aligns(&args[side], &mut sub, false);
        for e in sub {
            let mut a = args.clone();
            a[side] = e.text;
            out.push(ed(&format!("memcpy:side{side} {}", e.kind), rebuild(&a)));
        }
    }
    if l.contains("tail call") {
        out.push(ed("memcpy:drop tail", l.replacen("tail call", "call", 1)));
    } else {
        out.push(ed("memcpy:add tail", l.replacen("call", "tail call", 1)));
    }
    let suf = if l.contains(".p0.p0.i64(") {
        ".p0.p0.i64("
    } else {
        ".p0.p0.i32("
    };
    for (kind, new) in [
        (
            "memcpy:suffix len type",
            if suf.contains("i64") {
                ".p0.p0.i32("
            } else {
                ".p0.p0.i64("
            },
        ),
        ("memcpy:suffix p1", &suf.replacen(".p0.p0", ".p0.p1", 1)),
        ("memcpy:inline", &suf.replacen(".p0", ".inline.p0", 1)),
    ] {
        out.push(ed(kind, l.replacen(suf, new, 1)));
    }
    out.push(ed(
        "memcpy:memmove",
        l.replacen("@llvm.memcpy", "@llvm.memmove", 1),
    ));
    out
}

/// The aimed edits of an `alloca` line.
pub fn alloca(l: &str) -> Vec<Ed> {
    let mut out = Vec::new();
    let s = l.find('[').expect("[");
    let e = l[s..].find(" x ").map(|i| s + i).expect("x");
    let n: u64 = l[s + 1..e].parse().unwrap_or(0);
    for (kind, v) in [
        ("count+1", n + 1),
        ("count-1", n.saturating_sub(1)),
        ("count:0", 0),
        ("count*2", n * 2),
    ] {
        out.push(ed(
            &format!("alloca:{kind}"),
            format!("{}{v}{}", &l[..=s], &l[e..]),
        ));
    }
    out.push(ed("alloca:elem i16", l.replacen("x i8]", "x i16]", 1)));
    out.push(ed("alloca:elem i1", l.replacen("x i8]", "x i1]", 1)));
    out.push(ed(
        "alloca:scalar i32",
        format!("{}i32{}", &l[..s], &l[l.find(']').expect("]") + 1..]),
    ));
    out.push(ed(
        "alloca:array count i32 2",
        l.replacen("], align", "], i32 2, align", 1),
    ));
    out.push(ed(
        "alloca:array count i64 1",
        l.replacen("], align", "], i64 1, align", 1),
    ));
    aligns(l, &mut out, true);
    out.push(ed("alloca:addrspace(5)", format!("{l}, addrspace(5)")));
    out.push(ed("alloca:addrspace(0)", format!("{l}, addrspace(0)")));
    out.push(ed(
        "alloca:inalloca",
        l.replacen("alloca [", "alloca inalloca [", 1),
    ));
    out
}

/// The aimed edits of an `insertvalue` line.
pub fn insertvalue(l: &str) -> Vec<Ed> {
    let mut out = Vec::new();
    let (head, idx) = l.rsplit_once(", ").expect(",");
    for (kind, v) in [
        ("index other", if idx == "0" { "1" } else { "0" }),
        ("index 2", "2"),
        ("index 0, 0", "0, 0"),
    ] {
        out.push(ed(&format!("insertvalue:{kind}"), format!("{head}, {v}")));
    }
    for (kind, from, to) in [
        ("agg {i32,i64}", "{ i32, i32 }", "{ i32, i64 }"),
        ("agg {i64,i32}", "{ i32, i32 }", "{ i64, i32 }"),
        ("agg [2 x i32]", "{ i32, i32 }", "[2 x i32]"),
        ("agg {i32,i32,i32}", "{ i32, i32 }", "{ i32, i32, i32 }"),
        ("value i64", "}, i32 ", "}, i64 "),
        ("value i16", "}, i32 ", "}, i16 "),
        ("poison->undef", " poison,", " undef,"),
        ("poison->zeroinitializer", " poison,", " zeroinitializer,"),
    ] {
        let mut sub = Vec::new();
        each_occurrence(l, from, to, &format!("insertvalue:{kind}"), &mut sub);
        out.extend(sub);
    }
    if let Some(i) = l.find("} %") {
        let e = l[i + 2..].find(',').map(|j| i + 2 + j).unwrap_or(l.len());
        out.push(ed(
            "insertvalue:agg local->poison",
            format!("{}poison{}", &l[..i + 2], &l[e..]),
        ));
    }
    if let Some(i) = l.find("}, i32 %").or_else(|| l.find(", i32 %")) {
        let s = l[i..].find('%').map(|j| i + j).expect("%");
        let e = l[s..].find(',').map(|j| s + j).unwrap_or(l.len());
        for v in ["0", "poison", "undef"] {
            out.push(ed(
                &format!("insertvalue:value->{v}"),
                format!("{}{v}{}", &l[..s], &l[e..]),
            ));
        }
    }
    out
}

/// The aimed edits of a debug record.
pub fn debug(l: &str) -> Vec<Ed> {
    let mut out = Vec::new();
    for (a, b) in [
        ("#dbg_value(", "#dbg_declare("),
        ("#dbg_declare(", "#dbg_value("),
        ("#dbg_value(", "#dbg_assign("),
        ("#dbg_declare(", "#dbg_label("),
    ] {
        if l.contains(a) {
            out.push(ed(
                &format!("debug:{}->{}", &a[5..a.len() - 1], &b[5..b.len() - 1]),
                l.replacen(a, b, 1),
            ));
        }
    }
    let open = l.find('(').expect("(");
    let close = close_of(l, open);
    let args: Vec<String> = split_top(&l[open + 1..close], ',')
        .iter()
        .map(|a| a.trim().to_string())
        .collect();
    let rebuild = |a: &[String]| format!("{}({}){}", &l[..open], a.join(", "), &l[close + 1..]);
    let loc = args[0].clone();
    let mut locs: Vec<(&str, String)> = Vec::new();
    if let Some((ty, v)) = loc.split_once(' ') {
        if !loc.starts_with("!DIArgList") {
            for other in ["ptr", "i32", "i64", "i8"] {
                if other != ty {
                    locs.push(("loc type", format!("{other} {v}")));
                }
            }
            for v2 in ["poison", "undef", "0"] {
                if v2 != v {
                    locs.push(("loc value", format!("{ty} {v2}")));
                }
            }
            locs.push(("loc metadata", format!("metadata {ty} {v}")));
            locs.push(("loc !{}", "!{}".to_string()));
            locs.push(("loc DIArgList", format!("!DIArgList({loc})")));
        } else {
            let inner = &loc[11..loc.len() - 1];
            let items = split_top(inner, ',');
            if items.len() > 1 {
                locs.push((
                    "arglist drop item",
                    format!("!DIArgList({})", items[..items.len() - 1].join(",")),
                ));
            }
            locs.push(("arglist->first item", items[0].trim().to_string()));
        }
    }
    for (kind, v) in locs {
        let mut a = args.clone();
        a[0] = v;
        out.push(ed(&format!("debug:{kind}"), rebuild(&a)));
    }
    if args.len() == 4 {
        for (k, name) in [(1, "variable"), (3, "location")] {
            let mut a = args.clone();
            a[k] = "!99999999".into();
            out.push(ed(&format!("debug:{name} missing"), rebuild(&a)));
        }
        let mut a = args.clone();
        a.swap(1, 3);
        out.push(ed("debug:variable<->location", rebuild(&a)));
        let mut a = args.clone();
        a.pop();
        out.push(ed("debug:drop last argument", rebuild(&a)));
        let mut a = args.clone();
        a.push("!1".into());
        out.push(ed("debug:extra argument", rebuild(&a)));
        let ex = &args[2];
        let inner = &ex[14..ex.len() - 1];
        for (kind, v) in [
            ("expr bogus op", "DW_OP_bogus".to_string()),
            (
                "expr plus_uconst no operand",
                "DW_OP_plus_uconst".to_string(),
            ),
            (
                "expr extra arg ref",
                if inner.is_empty() {
                    "DW_OP_LLVM_arg, 3".into()
                } else {
                    format!("{inner}, DW_OP_LLVM_arg, 3")
                },
            ),
            ("expr emptied", String::new()),
            (
                "expr fragment",
                if inner.is_empty() {
                    "DW_OP_LLVM_fragment, 0, 999".into()
                } else {
                    format!("{inner}, DW_OP_LLVM_fragment, 0, 999")
                },
            ),
        ] {
            if v == inner {
                continue;
            }
            let mut a = args.clone();
            a[2] = format!("!DIExpression({v})");
            out.push(ed(&format!("debug:{kind}"), rebuild(&a)));
        }
    }
    out
}

/// The aimed edits of a panic call (`next`: the line after it).
pub fn panic(l: &str, next: &str, globals: &[String], callees: &[String], sym: &str) -> Vec<Ed> {
    let mut out = Vec::new();
    let at = l.find('@').expect("@");
    let open = at + l[at..].find('(').expect("(");
    let close = close_of(l, open);
    let callee = &l[at..open];
    let args: Vec<String> = if open + 1 == close {
        Vec::new()
    } else {
        split_top(&l[open + 1..close], ',')
            .iter()
            .map(|a| a.trim().to_string())
            .collect()
    };
    let tail = &l[close + 1..];
    let rebuild = |c: &str, a: &[String], t: &str| format!("{}{c}({}){t}", &l[..at], a.join(", "));
    for k in 0..args.len() {
        let mut a = args.clone();
        a.remove(k);
        out.push(ed("panic:drop argument", rebuild(callee, &a, tail)));
        let mut a = args.clone();
        a.insert(k, args[k].clone());
        out.push(ed("panic:double argument", rebuild(callee, &a, tail)));
        let x = &args[k];
        let v = x.rsplit(' ').next().unwrap_or("");
        let pre = &x[..x.len() - v.len()];
        if let Ok(n) = v.parse::<i64>() {
            let mut a = args.clone();
            a[k] = format!("{pre}{}", n + 1);
            out.push(ed("panic:int argument +1", rebuild(callee, &a, tail)));
        }
        if v.starts_with('@') {
            if let Some(g) = globals.iter().find(|g| g.as_str() != v) {
                let mut a = args.clone();
                a[k] = format!("{pre}{g}");
                out.push(ed(
                    "panic:global argument->another",
                    rebuild(callee, &a, tail),
                ));
            }
            let mut a = args.clone();
            a[k] = format!("{pre}@zz_missing_g");
            out.push(ed(
                "panic:global argument->missing",
                rebuild(callee, &a, tail),
            ));
        }
        for w in ["noundef ", "nonnull ", "noalias ", "readonly "] {
            if x.contains(w) {
                let mut a = args.clone();
                a[k] = x.replacen(w, "", 1);
                out.push(ed(
                    &format!("panic:arg drop {}", w.trim()),
                    rebuild(callee, &a, tail),
                ));
            }
        }
        if x.contains("readonly ") {
            let mut a = args.clone();
            a[k] = x.replacen("readonly ", "writeonly ", 1);
            out.push(ed(
                "panic:arg readonly->writeonly",
                rebuild(callee, &a, tail),
            ));
        }
        let mut sub = Vec::new();
        aligns(x, &mut sub, false);
        for e in sub {
            let mut a = args.clone();
            a[k] = e.text;
            out.push(ed(
                &format!("panic:arg {}", e.kind),
                rebuild(callee, &a, tail),
            ));
        }
        let ty = x.split(' ').next().unwrap_or("");
        let other = if ty == "ptr" { "i64" } else { "ptr" };
        let mut a = args.clone();
        a[k] = format!("{other}{}", &x[ty.len()..]);
        out.push(ed(
            &format!("panic:arg type {ty}->{other}"),
            rebuild(callee, &a, tail),
        ));
    }
    let mut a = args.clone();
    a.push("i32 noundef 7".into());
    out.push(ed("panic:extra argument", rebuild(callee, &a, tail)));
    out.push(ed(
        "panic:callee->missing",
        rebuild("@zz_missing_f", &args, tail),
    ));
    if let Some(c) = callees.iter().find(|c| c.as_str() != callee) {
        out.push(ed(
            "panic:callee->another declared",
            rebuild(c, &args, tail),
        ));
    }
    out.push(ed(
        "panic:callee->the function itself",
        rebuild(&format!("@{sym}"), &args, tail),
    ));
    let g = tail.trim();
    out.push(ed(
        "panic:group->missing",
        rebuild(callee, &args, &tail.replacen(g, "#99999999", 1)),
    ));
    out.push(ed("panic:group dropped", rebuild(callee, &args, "")));
    out.push(ed("panic:drop tail", l.replacen("tail call", "call", 1)));
    out.push(ed(
        "panic:notail",
        l.replacen("tail call", "notail call", 1),
    ));
    out.push(ed(
        "panic:void->i32",
        l.replacen("call void", "call i32", 1),
    ));
    if next.trim() == "unreachable" {
        out.push(Ed {
            kind: "panic:following unreachable dropped".into(),
            text: l.to_string(),
            drop_next: true,
        });
    }
    out
}

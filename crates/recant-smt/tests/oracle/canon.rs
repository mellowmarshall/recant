//! The metamorphic oracle's reading of LLVM's own output (#509's third
//! review, kept by #516): rustc's `llvm-dis` text (or a module's own text)
//! parsed into its top-level entities, and per function a canonical
//! projection: its body and what it depends on (the target lines, the
//! globals it reaches, its callees' declarations, its attribute groups and
//! metadata inlined, since `llvm-dis` renumbers them). [`Norm`] levels
//! drop, one kind at a time, what neither reader reads (metadata, function
//! attributes, alignments, the globals only a call's arguments reach, a
//! declaration's parameters, the other top-level lines), so a change of
//! LLVM's meaning that both readers read alike is named by its kind.

use std::collections::{BTreeMap, BTreeSet};

/// The kinds of change neither reader reads, in the order they are dropped.
pub const NORMS: [&str; 6] = [
    "metadata",
    "function attributes",
    "alignment",
    "a global only a call's arguments reach",
    "a declaration's parameters",
    "another top-level line",
];

/// A parsed module: entities by name, in LLVM's text form.
#[derive(Default)]
pub struct Module {
    head: Vec<String>,
    globals: BTreeMap<String, String>,
    declares: BTreeMap<String, String>,
    groups: BTreeMap<String, String>,
    meta: BTreeMap<String, String>,
    bodies: BTreeMap<String, Vec<String>>,
    other: Vec<String>,
}

/// `line` before its `;` comment (outside strings), trimmed at the end.
fn code(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => return line[..i].trim_end(),
            _ => {}
        }
    }
    line.trim_end()
}

/// A name with its sigil, as LLVM prints it: quotes dropped when the
/// name needs none, `\XX` escapes decoded.
fn name_at(s: &str, sigil: char) -> Option<(String, usize)> {
    let at = s.find(sigil)?;
    let rest = &s[at + 1..];
    if let Some(q) = rest.strip_prefix('"') {
        let end = q.find('"')?;
        let mut out = String::new();
        let b = &q.as_bytes()[..end];
        let mut i = 0;
        while i < b.len() {
            match (b[i], b.get(i + 1..i + 3)) {
                (b'\\', Some(h)) if h.iter().all(u8::is_ascii_hexdigit) => {
                    let v = u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
                    out.push(char::from(v));
                    i += 3;
                }
                (c, _) => {
                    out.push(char::from(c));
                    i += 1;
                }
            }
        }
        return Some((format!("{sigil}{out}"), at + end + 3));
    }
    let n = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || "-$._".contains(c)))
        .unwrap_or(rest.len());
    (n > 0).then(|| (format!("{sigil}{}", &rest[..n]), at + 1 + n))
}

/// Every `@name` of `s`, as LLVM prints it.
fn globals_in(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((n, end)) = name_at(&s[from..], '@') {
        out.push(n);
        from += end;
    }
    out
}

/// The module text `text` by entity.
pub fn parse(text: &str) -> Module {
    let mut m = Module::default();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        let l = code(lines[i]);
        i += 1;
        if l.is_empty() || l.starts_with("source_filename") {
            continue;
        }
        if l.starts_with("target ") {
            m.head.push(l.to_string());
        } else if l.starts_with("define ") {
            let name = l
                .find(" @")
                .and_then(|a| name_at(&l[a..], '@'))
                .map(|n| n.0);
            let mut body = vec![l.to_string()];
            while i < lines.len() {
                let b = code(lines[i]);
                i += 1;
                if !b.is_empty() {
                    body.push(b.to_string());
                }
                if b == "}" {
                    break;
                }
            }
            m.bodies.insert(name.unwrap_or_default(), body);
        } else if l.starts_with("declare ") {
            let name = l
                .find(" @")
                .and_then(|a| name_at(&l[a..], '@'))
                .map(|n| n.0);
            m.declares.insert(name.unwrap_or_default(), l.to_string());
        } else if let Some(rest) = l.strip_prefix("attributes #") {
            let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let content = l.split_once(" = ").map_or("", |x| x.1);
            m.groups.entry(id).or_insert_with(|| content.to_string());
        } else if l.starts_with('!') && l[1..].starts_with(|c: char| c.is_ascii_digit()) {
            let (id, v) = l[1..].split_once(" = ").unwrap_or((&l[1..], ""));
            m.meta.insert(id.to_string(), v.to_string());
        } else if l.starts_with('@') && l.contains(" = ") {
            let (n, end) = name_at(l, '@').unwrap_or_default();
            m.globals
                .insert(n, l[end..].trim_start_matches(" = ").to_string());
        } else {
            m.other.push(l.to_string());
        }
    }
    m
}

/// `s` with each `#N` (`group`) or `!N` (`meta`) replaced by `f(N)`.
fn subst(s: &str, mark: char, f: &mut dyn FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find(mark) {
        let digits: String = rest[at + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        out.push_str(&rest[..at]);
        if digits.is_empty() {
            out.push(mark);
        } else {
            out.push_str(&f(&digits));
        }
        rest = &rest[at + 1 + digits.len()..];
    }
    out.push_str(rest);
    out
}

/// `s` without its `align N` tokens and its metadata attachments.
fn drop_words(s: &str, align: bool, meta: bool) -> String {
    let t: Vec<&str> = s.split(' ').collect();
    let mut out: Vec<&str> = Vec::new();
    let mut k = 0;
    while k < t.len() {
        let w = t[k].trim_end_matches(',');
        let attachment = meta
            && w.starts_with('!')
            && w.len() > 1
            && k + 1 < t.len()
            && t[k + 1].starts_with('!');
        if (align && w == "align" && k + 1 < t.len()) || attachment {
            k += 2;
            continue;
        }
        out.push(t[k]);
        k += 1;
    }
    out.join(" ")
        .replace(", ,", ",")
        .trim_end_matches(',')
        .to_string()
}

/// The canonical string of function `f` and what it depends on, with the
/// first `level` kinds of [`NORMS`] dropped; `None` when `f` is no
/// function of `m`.
pub fn project(m: &Module, f: &str, level: usize) -> Option<String> {
    let body = m.bodies.get(f)?;
    let (meta, attrs, align, calls, params, other) = (
        level > 0,
        level > 1,
        level > 2,
        level > 3,
        level > 4,
        level > 5,
    );
    let mut memo: BTreeMap<String, String> = BTreeMap::new();
    let mut node = |n: &str| meta_text(m, n, &mut memo, 0);
    let mut line = |s: &str| {
        let s = drop_words(s, align, meta);
        // the function attributes dropped: each `#N` reference whole, as
        // LLVM prints no reference to a group of no attribute (#572)
        let s = match attrs {
            true => drop_groups(&s),
            false => subst(&s, '#', &mut |n| {
                format!("#{{{}}}", m.groups.get(n).map_or("?", String::as_str))
            }),
        };
        match meta {
            true => subst(&s, '!', &mut |_| "!".to_string()),
            false => subst(&s, '!', &mut node),
        }
    };
    let mut out: Vec<String> = m.head.clone();
    out.extend(body.iter().map(|b| line(b)));
    let mut todo: Vec<String> = Vec::new();
    for b in body {
        let found = globals_in(b);
        match (calls, b.contains("call ")) {
            (true, true) => todo.extend(found.into_iter().take(1)),
            _ => todo.extend(found),
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::from([f.to_string()]);
    while let Some(g) = todo.pop() {
        if !seen.insert(g.clone()) {
            continue;
        }
        if let Some(def) = m.globals.get(&g) {
            out.push(format!("{g} = {}", line(def)));
            todo.extend(globals_in(def));
        } else if let Some(d) = m.declares.get(&g) {
            out.push(if params {
                format!("declare {g}")
            } else {
                line(d)
            });
        } else if let Some(callee) = m.bodies.get(&g) {
            // a function of the module: its whole body, which both readers
            // inline into a caller (#766)
            out.extend(callee.iter().map(|b| line(b)));
            todo.extend(callee.iter().flat_map(|b| globals_in(b)));
        } else {
            out.push(format!("{g} = ?"));
        }
    }
    if !other {
        out.extend(
            m.other
                .iter()
                .filter(|l| !(meta && l.starts_with('!')))
                .cloned(),
        );
    }
    Some(out.join("\n"))
}

fn meta_text(m: &Module, n: &str, memo: &mut BTreeMap<String, String>, depth: u32) -> String {
    if let Some(s) = memo.get(n) {
        return s.clone();
    }
    if depth > 30 {
        return format!("!{n}");
    }
    memo.insert(n.to_string(), format!("!{n}"));
    let raw = m.meta.get(n).cloned().unwrap_or_else(|| "?".to_string());
    let s = format!(
        "{{{}}}",
        subst(&raw, '!', &mut |k| meta_text(m, k, memo, depth + 1))
    );
    memo.insert(n.to_string(), s.clone());
    s
}

/// The instruction words of LLVM 23's parser, with the call markers.
const INSTRUCTIONS: [&str; 69] = [
    "unreachable",
    "ret",
    "br",
    "switch",
    "indirectbr",
    "invoke",
    "resume",
    "cleanupret",
    "catchret",
    "catchswitch",
    "catchpad",
    "cleanuppad",
    "callbr",
    "fneg",
    "add",
    "sub",
    "mul",
    "shl",
    "fadd",
    "fsub",
    "fmul",
    "fdiv",
    "frem",
    "sdiv",
    "udiv",
    "lshr",
    "ashr",
    "urem",
    "srem",
    "or",
    "and",
    "xor",
    "icmp",
    "fcmp",
    "uitofp",
    "zext",
    "trunc",
    "sext",
    "bitcast",
    "addrspacecast",
    "fptoui",
    "fptosi",
    "inttoptr",
    "ptrtoaddr",
    "ptrtoint",
    "fptrunc",
    "fpext",
    "sitofp",
    "select",
    "va_arg",
    "extractelement",
    "insertelement",
    "shufflevector",
    "phi",
    "landingpad",
    "freeze",
    "call",
    "tail",
    "musttail",
    "notail",
    "alloca",
    "load",
    "store",
    "cmpxchg",
    "atomicrmw",
    "fence",
    "getelementptr",
    "extractvalue",
    "insertvalue",
];

/// The attribute words of group content `s` (`{ a "k"="v" f(x, y) }`), as a set.
fn attribute_set(s: &str) -> BTreeSet<String> {
    let (mut out, mut cur, mut depth, mut quoted) = (BTreeSet::new(), String::new(), 0, false);
    for c in s
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .chars()
    {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            ' ' if !quoted && depth == 0 => {
                if !cur.is_empty() {
                    out.insert(std::mem::take(&mut cur));
                }
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.insert(cur);
    }
    // LLVM prints `f(x, y)`: no space after `(` or before `)`, and
    // `memory(...)` in one form of its meaning (#572)
    out.into_iter()
        .map(|w| w.replace("( ", "(").replace(" )", ")"))
        .map(|w| memory(&w).unwrap_or(w))
        .collect()
}

/// The memory locations in LLVM's order (`IRMemLocation`), `other` being
/// the default's.
const LOCATIONS: [&str; 5] = [
    "argmem",
    "inaccessiblemem",
    "errnomem",
    "other",
    "target_mem",
];

/// A `memory(...)` word as LLVM prints its meaning: the default access
/// (that of `other`) first, unless it is `none` while another location's
/// is not, then each location whose access is not the default's.
fn memory(w: &str) -> Option<String> {
    let inner = w.strip_prefix("memory(")?.strip_suffix(')')?;
    let mut access: BTreeMap<&str, &str> = LOCATIONS.iter().map(|l| (*l, "none")).collect();
    for part in inner.split(',').map(str::trim) {
        match part.split_once(':') {
            Some((loc, a)) => {
                access.insert(loc.trim(), a.trim());
            }
            None => access.values_mut().for_each(|v| *v = part),
        }
    }
    let other = access["other"];
    let mut out: Vec<String> = Vec::new();
    if other != "none" || access.values().all(|a| *a == other) {
        out.push(other.to_string());
    }
    let mut order: Vec<&str> = LOCATIONS.to_vec();
    order.extend(access.keys().filter(|k| !LOCATIONS.contains(k)));
    for loc in order.into_iter().filter(|l| *l != "other") {
        if access[loc] != other {
            out.push(format!("{loc}: {}", access[loc]));
        }
    }
    Some(format!("memory({})", out.join(", ")))
}

/// `s` without its `#N` attribute group references (whole tokens).
fn drop_groups(s: &str) -> String {
    let group =
        |t: &str| t.len() > 1 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_digit());
    s.split(' ')
        .filter(|t| !group(t))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The module's structure as the readers' module text rules claim it:
/// the names of its functions, declarations (but intrinsics) and globals, its other
/// top-level lines by kind (`module asm`, a comdat, a summary entry), each
/// function's instruction count, and each function's and declaration's
/// attribute words. Equal for a module's text and LLVM's reading of it
/// when every line holds one entity or one instruction, and every group
/// number names one group.
pub fn structure(m: &Module) -> BTreeMap<String, String> {
    let mut s = BTreeMap::new();
    let count = |b: &[String]| {
        b.iter()
            .skip(1)
            .filter(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                let at = if w.get(1) == Some(&"=") { 2 } else { 0 };
                w.get(at).is_some_and(|x| INSTRUCTIONS.contains(x))
            })
            .count()
    };
    let attrs = |line: &str| {
        let mut words = BTreeSet::new();
        let tail = line.rsplit_once(')').map_or(line, |x| x.1);
        subst(tail, '#', &mut |n| {
            // a group no line defines gives no words: LLVM reads it so (#572)
            words.extend(attribute_set(m.groups.get(n).map_or("{}", String::as_str)));
            String::new()
        });
        words.into_iter().collect::<Vec<_>>().join(" ")
    };
    for (n, b) in &m.bodies {
        s.insert(
            format!("define {n}"),
            format!("{} | {}", count(b), attrs(&b[0])),
        );
    }
    // LLVM declares an intrinsic a function uses by itself, with its own
    // attributes, whatever the text says: no intrinsic's declaration counts
    for (n, d) in m.declares.iter().filter(|(n, _)| !n.starts_with("@llvm.")) {
        s.insert(format!("declare {n}"), attrs(d));
    }
    for n in m.globals.keys() {
        s.insert(format!("global {n}"), String::new());
    }
    for l in m.other.iter().filter(|l| !l.starts_with('!')) {
        let kind = l
            .split([' ', '='])
            .next()
            .unwrap_or("")
            .chars()
            .take(1)
            .collect::<String>();
        *s.entry(format!("other {kind}")).or_default() += "+";
    }
    s
}

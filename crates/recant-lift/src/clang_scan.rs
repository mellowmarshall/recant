//! The clang front's refusals (`crate::clang`, #51): before any rewrite,
//! the lines of the function to lift and the attribute group it names
//! must hold no construct outside the integer subset, each refused by
//! name: floating point, varargs, exceptions, atomics and `volatile`,
//! inline assembly, debug records, a function attribute outside
//! [`WORDS`] and [`KEYS`], and a target that is not RV32IM.

/// The function attribute words the front drops (each a hint or an
/// assumption: dropping one is a refinement of the function).
const WORDS: [&str; 12] = [
    "mustprogress",
    "nofree",
    "norecurse",
    "nosync",
    "nounwind",
    "willreturn",
    "noinline",
    "optnone",
    "uwtable",
    "nocallback",
    "speculatable",
    "memory",
];

/// The string attribute keys the front drops; `target-cpu` and
/// `target-features` are checked ([`target`]).
const KEYS: [&str; 7] = [
    "no-trapping-math",
    "stack-protector-buffer-size",
    "target-cpu",
    "target-features",
    "frame-pointer",
    "min-legal-vector-width",
    "tune-cpu",
];

/// The `+` target features of an RV32IM function (`+m` among them).
const FEATURES: [&str; 5] = ["32bit", "i", "m", "zmmul", "relax"];

/// Each refused word, with the construct it names.
const REFUSED: [(&str, &[&str]); 5] = [
    (
        "floating point",
        &[
            "half",
            "bfloat",
            "float",
            "double",
            "fp128",
            "x86_fp80",
            "ppc_fp128",
            "fadd",
            "fsub",
            "fmul",
            "fdiv",
            "frem",
            "fneg",
            "fcmp",
            "fptoui",
            "fptosi",
            "uitofp",
            "sitofp",
            "fpext",
            "fptrunc",
        ],
    ),
    ("varargs", &["...", "va_arg"]),
    (
        "exceptions",
        &[
            "invoke",
            "landingpad",
            "resume",
            "personality",
            "catchswitch",
            "catchpad",
            "cleanuppad",
            "catchret",
            "cleanupret",
        ],
    ),
    (
        "atomics or volatile",
        &["atomicrmw", "cmpxchg", "fence", "atomic", "volatile"],
    ),
    ("inline assembly", &["asm"]),
];

/// The words of line `l` outside strings and its `;` comment, each with
/// the sigil (`%`, `@`, `!`, `#`) before it, if any.
fn words(l: &str) -> Vec<(Option<char>, String)> {
    let mut out = Vec::new();
    let (mut quoted, mut sigil, mut cur) = (false, None, String::new());
    let word = |c: char| c.is_ascii_alphanumeric() || "_.$-".contains(c);
    for c in l.chars().chain(Some(' ')) {
        if quoted {
            quoted = c != '"';
            continue;
        }
        if word(c) {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            out.push((sigil, std::mem::take(&mut cur)));
        }
        sigil = None;
        match c {
            ';' => break,
            '"' => quoted = true,
            '%' | '@' | '!' | '#' => sigil = Some(c),
            _ => {}
        }
    }
    out
}

/// Why line `l` of the function is refused, if it is.
pub(crate) fn line(l: &str) -> Option<String> {
    for (s, w) in words(l) {
        match (s, w.as_str()) {
            (Some('!'), "dbg") => return Some("debug info (`!dbg`; build without -g)".into()),
            (Some('#'), d) if d.starts_with("dbg_") => {
                return Some(format!("debug info (`#{d}`; build without -g)"));
            }
            (Some('@'), g) if g.starts_with("llvm.va_") => {
                return Some(format!("varargs (`@{g}`)"));
            }
            (None, x) => {
                if let Some((what, _)) = REFUSED.iter().find(|(_, ws)| ws.contains(&x)) {
                    return Some(format!("{what} (`{x}`)"));
                }
            }
            _ => {}
        }
    }
    None
}

/// The text of the string that starts at `s[0]` (`"`), and the rest.
fn string(s: &str) -> Option<(&str, &str)> {
    let end = s[1..].find('"')? + 1;
    Some((&s[1..end], &s[end + 1..]))
}

/// Why a target feature list `f` is not RV32IM's, if it is not.
fn target(f: &str) -> Option<String> {
    let on: Vec<&str> = f.split(',').filter_map(|x| x.strip_prefix('+')).collect();
    if let Some(x) = on.iter().find(|x| !FEATURES.contains(x)) {
        return Some(format!("a target that is not RV32IM (feature `+{x}`)"));
    }
    (!on.contains(&"m")).then(|| "a target that is not RV32IM (no `+m`)".to_string())
}

/// Why attribute group line `l` (`attributes #N = { ... }`) is refused,
/// if it is.
pub(crate) fn group(l: &str) -> Option<String> {
    let Some(body) = l
        .split_once('{')
        .and_then(|(_, r)| r.trim_end().strip_suffix('}'))
    else {
        return Some(format!("an attribute group of no known shape: `{l}`"));
    };
    let mut rest = body.trim_start();
    while !rest.is_empty() {
        if rest.starts_with('"') {
            let Some((k, r)) = string(rest) else {
                return Some(format!("an attribute group of no known shape: `{l}`"));
            };
            let (v, r) = match r.strip_prefix('=').and_then(string) {
                Some((v, r)) => (Some(v), r),
                None => (None, r),
            };
            if !KEYS.contains(&k) {
                return Some(format!("the clang function attribute `\"{k}\"`"));
            }
            match (k, v) {
                ("target-cpu", Some(v)) if v != "generic-rv32" => {
                    return Some(format!("a target that is not RV32IM (cpu `{v}`)"));
                }
                ("target-features", Some(v)) => {
                    if let Some(why) = target(v) {
                        return Some(why);
                    }
                }
                _ => {}
            }
            rest = r.trim_start();
            continue;
        }
        let end = rest.find([' ', '(']).unwrap_or(rest.len());
        let w = &rest[..end];
        if !WORDS.contains(&w) {
            return Some(format!("the clang function attribute `{w}`"));
        }
        rest = &rest[end..];
        if rest.starts_with('(') {
            let Some(close) = rest.find(')') else {
                return Some(format!("an attribute group of no known shape: `{l}`"));
            };
            rest = &rest[close + 1..];
        }
        rest = rest.trim_start();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{group, line};

    #[test]
    fn each_refused_construct_is_named() {
        assert_eq!(
            line("  %3 = fmul float %0, %1"),
            Some("floating point (`fmul`)".into())
        );
        assert!(line("define dso_local i32 @v(i32 noundef %0, ...) #3 {").is_some());
        assert!(line("  call void @llvm.va_start.p0(ptr nonnull %2)").is_some());
        assert!(line("  ret i32 %3, !dbg !12").is_some());
        assert_eq!(line("  %5 = add i32 %4, 1 ; float"), None);
        assert_eq!(line("  %5 = call i32 @float(i32 %4)"), None);
    }

    #[test]
    fn each_group_attribute_is_checked() {
        let ok = r#"attributes #0 = { mustprogress nounwind memory(none) "target-cpu"="generic-rv32" "target-features"="+32bit,+m,-a,-f" }"#;
        assert_eq!(group(ok), None);
        let f = ok.replace("+m,", "+m,+f,");
        assert!(group(&f).is_some_and(|w| w.contains("`+f`")));
        assert!(group(&ok.replace("nounwind", "strictfp")).is_some());
        assert!(group(&ok.replace("+m,", "")).is_some());
    }
}

//! The checker's gate of the module lines a function depends on (#509),
//! written apart from the lifter's (`recant_lift::gate_module`). Trusted
//! code. After the module's text passed its rules (`crate::llvm_gate_text`:
//! bytes, strings, line kinds, one data layout, one definition per name),
//! each module line a gated function depends on must be a production of
//! [`MODULE`] whole, printed as LLVM prints it ([`check`]): the definition
//! of each global a `getelementptr` or a copy reads, the definition of each
//! panic-argument global (`global` or `panic_location` plus its `@f` file
//! global, #584), each `declare` and `attributes #N` group a function or call
//! depends on (`crate::llvm_gate_decl`, #583), and each `#dbg_*` record's `!DILocalVariable`
//! and `!DILocation` metadata nodes (#577, #582).

use crate::llvm_gate::{Production, lit, matched, nat, one, pow2, whole};
use crate::llvm_lex::Token;
use crate::llvm_target::Target;

/// The module productions.
pub(crate) const MODULE: [Production; 6] = [
    ("global", false, global),
    ("panic_location", false, panic_location),
    ("panic_vtable", false, panic_vtable),
    ("declare", false, crate::llvm_gate_decl::declare),
    ("attributes", false, crate::llvm_gate_attr::attributes),
    ("datalayout", false, datalayout),
];

/// The count of bytes string text `s` prints, when it is LLVM's printing
/// of them: ` ` to `~` itself but `"` and `\`, `\` as `\\`, any other
/// byte `\XX` in upper-case hex.
fn string_bytes(s: &str) -> Option<usize> {
    let plain = |b: u8| (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\';
    let mut it = s.bytes();
    let mut n = 0;
    while let Some(b) = it.next() {
        if b == b'\\' {
            let h = it.next()?;
            if h == b'\\' {
                n += 1;
                continue;
            }
            let l = it.next()?;
            let digit = |d: u8| match d {
                b'0'..=b'9' => Some(d - b'0'),
                b'A'..=b'F' => Some(d - b'A' + 10),
                _ => None,
            };
            let v = digit(h)? * 16 + digit(l)?;
            if plain(v) || v == b'\\' {
                return None;
            }
        } else if !plain(b) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// `@g = private unnamed_addr|local_unnamed_addr constant [N x i8]
/// c"...", align N`, the string `N` bytes as LLVM prints them (on RV32IM and
/// Thumbv7em `dso_local local_unnamed_addr` for the second, #511, #2249).
fn global(t: &[&str], target: Target) -> bool {
    let exported = match target {
        Target::X86_64 | Target::Aarch64 => "local_unnamed_addr",
        Target::Riscv32 | Target::Thumbv7em => "dso_local local_unnamed_addr",
    };
    let read = || {
        let t = lit(one(t, crate::llvm_gate::global)?, "=")?;
        let t = lit(t, "private unnamed_addr").or_else(|| lit(t, exported))?;
        let t = lit(t, "constant [")?;
        let (n, t) = t.split_first()?;
        nat(n).then_some(())?;
        let (s, t) = lit(t, "x i8 ] c")?.split_first()?;
        let text = s.strip_prefix('"')?.strip_suffix('"')?;
        (string_bytes(text)? == n.parse::<usize>().ok()?).then_some(())?;
        one(lit(t, ", align")?, pow2)
    };
    whole(read())
}

/// `@g = private unnamed_addr constant <{ ptr, [N x i8] }> <{ ptr @f,
/// [N x i8] c"..." }>, align N`, rustc's panic-location global (#584).
fn panic_location(t: &[&str], _target: Target) -> bool {
    fn byte_array<'a, 'b>(s: &'a [&'b str]) -> Option<(usize, &'a [&'b str])> {
        let (len, rest) = lit(s, "[")?.split_first()?;
        nat(len).then_some(())?;
        Some((len.parse().ok()?, lit(rest, "x i8 ]")?))
    }
    let read = || {
        let t = lit(
            one(t, crate::llvm_gate::global)?,
            "= private unnamed_addr constant < { ptr ,",
        )?;
        let (ty_len, t) = byte_array(t)?;
        let (file_sym, t) = lit(t, "} > < { ptr")?.split_first()?;
        file_sym
            .strip_prefix('@')
            .is_some_and(|n| !n.starts_with("llvm.") && n != "rust_eh_personality")
            .then_some(())?;
        let (val_len, t) = byte_array(lit(t, ",")?)?;
        let (raw, t) = lit(t, "c")?.split_first()?;
        let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
        (ty_len == val_len && string_bytes(inner) == Some(ty_len)).then_some(())?;
        one(lit(t, "} > , align")?, pow2)
    };
    whole(read())
}

fn panic_vtable(t: &[&str], target: Target) -> bool {
    let read = || {
        match target {
            Target::X86_64 | Target::Aarch64 => return None,
            Target::Riscv32 | Target::Thumbv7em => {}
        }
        let t = one(t, |s| s.strip_prefix("@vtable.").is_some_and(nat))?;
        let t = crate::llvm_gate::opt(lit(t, "= private")?, "unnamed_addr");
        let t = lit(t, "constant < { [ 12 x i8 ] , ptr } > < { [ 12 x i8 ] c")?;
        let (raw, t) = t.split_first()?;
        let bytes = raw.strip_prefix('"')?.strip_suffix('"')?;
        (string_bytes(bytes) == Some(12)).then_some(())?;
        lit(
            one(lit(t, ", ptr")?, crate::llvm_gate::global)?,
            "} > , align 4",
        )
    };
    whole(read())
}

/// `target datalayout = "..."`, the module's target's layout.
fn datalayout(t: &[&str], target: Target) -> bool {
    let quoted = format!("\"{}\"", target.layout());
    t == ["target", "datalayout", "=", quoted.as_str()]
}

/// Each module line `pick` takes, as production `want` whole (after the
/// tail parser), recording its 0-based index; else `line N: what: why`.
fn each(
    (lines, target): (&[&str], Target),
    pick: &dyn Fn(&str) -> bool,
    want: &str,
    what: &str,
    seen: &mut Vec<usize>,
) -> Result<(), String> {
    for (k, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
        let found = crate::llvm_tail::text(l).and_then(|t| matched(t, &MODULE, target));
        match found {
            Ok((p, _)) if p == want => seen.push(k),
            Ok((p, _)) => {
                return Err(format!(
                    "line {}: {what}: a `{p}` line where a `{want}` line goes",
                    k + 1
                ));
            }
            Err(e) => return Err(format!("line {}: {what}: {e}", k + 1)),
        }
    }
    Ok(())
}

/// The module lines that the gated function lines `read` of a module of
/// `target` depend on, each a production (module doc); else the first
/// that is not, and why.
pub(crate) fn panic_store_symbol(ir: &str, name: &str, target: Target) -> bool {
    let data = format!("@{name} = ");
    let mut definitions = ir.lines().filter(|line| line.starts_with(&data));
    if let Some(raw) = definitions.next() {
        if definitions.next().is_some() || name.ends_with("5Debug3fmt") {
            return false;
        }
        return matches!(
            crate::llvm_tail::text(raw).and_then(|t| matched(t, &MODULE, target)),
            Ok(("global" | "panic_location" | "panic_vtable", _))
        );
    }
    if !name.starts_with("_RNvX") {
        return false;
    }
    let declaration = name.ends_with("7Display3fmt");
    let head = if declaration {
        format!("declare dso_local noundef zeroext i1 @{name}(")
    } else if name.ends_with("5Debug3fmt") {
        format!("define internal noundef zeroext i1 @{name}(")
    } else {
        return false;
    };
    let open = head.len() - 1;
    ir.lines()
        .filter(|line| line.starts_with(&head) && (declaration || line.ends_with(" {")))
        .filter_map(|line| crate::llvm_ir::parens(line, open).ok())
        .filter(|args| {
            matches!(crate::llvm_ir::split_top(args).as_slice(),
            [a, b] if a.starts_with("ptr ") && b.starts_with("ptr "))
        })
        .count()
        == 1
}

pub(crate) fn check(
    ir: &str,
    first: usize,
    read: &[(&str, Vec<Token>)],
    target: Target,
) -> Result<(), String> {
    let named = |g: &str| !g.starts_with("llvm.") && g != "rust_eh_personality";
    let mut tables = Vec::new();
    let mut panic_globals = Vec::new();
    for (k, (p, toks)) in read.iter().enumerate() {
        let mut globals = toks.iter().filter_map(|t| t.0.strip_prefix('@'));
        match *p {
            "getelementptr" | "memcpy" | "phi" => tables.extend(globals.filter(|g| named(g))),
            "panic" if globals.next().is_some() => {
                panic_globals.extend(globals.map(|g| (first + k, g)));
            }
            _ => {}
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    let defs: std::collections::HashSet<&str> = lines
        .iter()
        .filter_map(|l| l.split_once(" = ").map(|(h, _)| h))
        .filter(|h| h.starts_with('@'))
        .collect();
    for &(line_no, g) in &panic_globals {
        if g.starts_with("llvm.") || !defs.contains(format!("@{g}").as_str()) {
            return Err(format!(
                "line {line_no}: the panic argument `@{g}` has no definition in the module"
            ));
        }
    }
    let mut global_lines = Vec::new();
    for g in &tables {
        let head = format!("@{g} = ");
        let what = format!("the definition of `@{g}`");
        each(
            (&lines, target),
            &|l| l.starts_with(&head),
            "global",
            &what,
            &mut global_lines,
        )?;
    }
    for &(_, g) in &panic_globals {
        let head = format!("@{g} = ");
        let what = format!("the definition of `@{g}`");
        for (k, l) in lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with(&head))
        {
            match crate::llvm_tail::text(l).and_then(|t| matched(t, &MODULE, target)) {
                Ok(("panic_location", toks)) => {
                    let f = toks
                        .iter()
                        .filter_map(|tk| tk.0.strip_prefix('@'))
                        .nth(1)
                        .unwrap_or_default();
                    if !defs.contains(format!("@{f}").as_str()) {
                        return Err(format!(
                            "line {}: {what}: `@{f}` has no definition in the module",
                            k + 1
                        ));
                    }
                    let fhead = format!("@{f} = ");
                    let fwhat = format!("the definition of `@{f}`");
                    each(
                        (&lines, target),
                        &|fl| fl.starts_with(&fhead),
                        "global",
                        &fwhat,
                        &mut global_lines,
                    )?;
                }
                Ok(("panic_vtable", toks)) => {
                    let method = toks
                        .iter()
                        .rev()
                        .find_map(|t| t.0.strip_prefix('@'))
                        .unwrap_or_default();
                    if !crate::llvm_ir::defines(ir).iter().any(|s| s == method) {
                        return Err(format!(
                            "line {}: {what}: vtable method @{method} has no definition in the module",
                            k + 1
                        ));
                    }
                }
                Ok(("global", _)) => {}
                Ok((p, _)) => return Err(format!("line {}: {what}: unexpected `{p}`", k + 1)),
                Err(e) => return Err(format!("line {}: {what}: {e}", k + 1)),
            }
            global_lines.push(k);
        }
    }
    crate::llvm_gate_decl::check(&lines, first, read, target, &MODULE)?;
    crate::llvm_gate_meta::check(&lines, first, read, &global_lines)
}

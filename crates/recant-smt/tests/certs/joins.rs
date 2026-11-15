//! The join test (#509's re-check), the machine check of the module text's
//! property: every line of the module holds exactly one top-level entity
//! or one part of one. For each ordered pair of line kinds (the 10 module
//! level kinds, a body line, a label and the `}` line), real lines A and B
//! of real modules: A's code joined to B (`A + " " + B`, before A's own
//! `;` comment) in place of A, with B kept and with B's line removed. Both
//! readers refuse each, by the name of a module text rule; with B kept, at
//! A's line. Where A or B is a blank line or a comment, the joined line
//! holds one entity (or none): both readers then agree. #516 adds the join
//! with no space (`A + B`) wherever LLVM's lexer ends a token at the
//! junction (A's last token is punctuation, a string or digits, or B's
//! first character starts no name), so LLVM reads B as a second entity;
//! elsewhere `A + B` is one longer token for LLVM, not a join.

use crate::support::ir;
use recant_smt::llvm_ir;

use super::grammar::grammar_ir::small;
use super::grammar::symbol;

/// The kinds of a module line: the 10 module level ones, then a body
/// line, a label and the `}` line.
const KINDS: [&str; 13] = [
    "blank",
    "comment",
    "source",
    "layout",
    "triple",
    "global",
    "declare",
    "define",
    "attributes",
    "metadata",
    "body",
    "label",
    "close",
];

/// The text rules' refusals (each reader has the same texts).
const RULES: [&str; 4] = [
    "a module line of no allowed kind",
    "a module line that does not lex",
    "a name defined twice in the module",
    "not exactly one data layout, rustc's",
];

/// The kind of line `k` of `lines` (`None`: a line no join takes: a body's
/// blank line, a continuation line of a multi-line instruction, `  ]`).
fn kind(lines: &[&str], k: usize) -> Option<&'static str> {
    let l = lines[k];
    let inside = lines[..k]
        .iter()
        .rev()
        .find(|x| x.starts_with("define ") || **x == "}")
        .is_some_and(|x| x.starts_with("define "));
    let starts = |w: &str| l.starts_with(w);
    Some(match () {
        _ if inside && l == "}" => "close",
        _ if inside && l.is_empty() => return None,
        _ if inside && starts(" ") => {
            let t = l.trim_start();
            let first = t.split([' ', '(']).next().unwrap_or_default();
            let opcodes = [
                "store",
                "ret",
                "br",
                "call",
                "tail",
                "switch",
                "unreachable",
            ];
            if t.starts_with('%') || t.starts_with("#dbg") || opcodes.contains(&first) {
                "body"
            } else {
                return None;
            }
        }
        _ if inside => "label",
        _ if l.is_empty() => "blank",
        _ if starts(";") => "comment",
        _ if starts("source_filename") => "source",
        _ if starts("target datalayout") => "layout",
        _ if starts("target triple") => "triple",
        _ if starts("@") => "global",
        _ if starts("declare ") => "declare",
        _ if starts("define ") => "define",
        _ if starts("attributes #") => "attributes",
        _ if starts("!") => "metadata",
        _ => return None,
    })
}

/// The text of a line before ` = ` (a definition's head), or the line.
fn head(l: &str) -> &str {
    l.find(" = ").map_or(l, |e| &l[..e])
}

/// Base module `i`: the module's header (the lines before its first blank
/// line: rustc's comment, `source_filename`, the layout and the triple,
/// under the marker comment of a committed fixture, #533), the small
/// module of `sym` (its globals, `declare`s and attribute groups) with one
/// more unread global, `declare` and group each, the function after its
/// `; Function Attrs` comment, and three metadata lines; every line
/// rustc's own but the marker.
fn base(ir: &str, sym: &str, i: usize) -> String {
    let all: Vec<&str> = ir.lines().collect();
    let (small, at) = small(ir, sym);
    let small: Vec<&str> = small.lines().collect();
    let header = all.iter().position(|l| l.is_empty()).expect("a blank line");
    let mut out: Vec<&str> = all[..header].to_vec();
    out.push("");
    out.extend(small[..at].iter().filter(|l| !l.starts_with("target")));
    let heads: Vec<&str> = out.iter().map(|l| head(l)).collect();
    for (what, n) in [("@", i), ("declare ", i), ("attributes #", i)] {
        let extra = all
            .iter()
            .filter(|l| l.starts_with(what) && !heads.contains(&head(l)) && !l.contains(sym))
            .nth(n)
            .expect("an unread line");
        out.push(extra);
    }
    let define = all.iter().position(|l| *l == small[at]).expect("define");
    if all[define - 1].starts_with("; Function Attrs") {
        out.push(all[define - 1]);
    }
    out.extend(&small[at..]);
    out.push("");
    let meta: Vec<&str> = all.iter().copied().filter(|l| l.starts_with('!')).collect();
    out.extend(&meta[3 * i..3 * i + 3]);
    out.join("\n") + "\n"
}

/// The joined line: A's code, ` `, B, then A's `;` comment if it has one.
fn join(a: &str, b: &str) -> String {
    let mut quoted = false;
    let cut = a.char_indices().find(|&(_, c)| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    match cut {
        Some((at, _)) => format!("{} {b} {}", a[..at].trim_end(), &a[at..]),
        None => format!("{a} {b}"),
    }
}

/// The joined line with no space, A's code then B, where LLVM's lexer
/// ends a token at the junction; `None` where it would read one token.
fn join_tight(a: &str, b: &str) -> Option<String> {
    let name = |c: char| c.is_ascii_alphanumeric() || "-$._".contains(c);
    let mut quoted = false;
    let cut = a
        .char_indices()
        .find(|&(_, c)| {
            quoted ^= c == '"';
            c == ';' && !quoted
        })
        .map_or(a.len(), |x| x.0);
    let (code, comment, b) = (a[..cut].trim_end(), &a[cut..], b.trim_start());
    let (last, first) = (code.chars().last()?, b.chars().next()?);
    let run = &code[code.trim_end_matches(name).len()..];
    let digits = !run.is_empty() && run.bytes().all(|c| c.is_ascii_digit());
    let ends = !name(first)
        || !name(last)
        || (digits && (first.is_ascii_alphabetic() || first == '_' || first == '$'));
    ends.then(|| match comment {
        "" => format!("{code}{b}"),
        _ => format!("{code}{b} {comment}"),
    })
}

/// Both readers on `text` reading `sym`: each refusal's text, or `None`.
fn readers(text: &str, sym: &str) -> (Option<String>, Option<String>) {
    let lifter = recant_lift::lift(text, sym).err().map(|e| e.to_string());
    (lifter, llvm_ir::read(text, sym).err())
}

/// For 10 base modules (10 functions both readers take) and each ordered
/// pair of the 13 line kinds: A the line of its kind at the base's index,
/// B another line of its kind in the base (or, if the base has none, the
/// next base's), joined with B kept and with B removed.
#[test]
fn a_line_joined_to_any_other_kind_is_refused_by_both_readers() {
    joined(ir::ir_host());
}

/// The same on the RV32IM module of the kernels fixture (#511).
#[test]
fn a_line_joined_to_any_other_kind_is_refused_on_rv32im() {
    joined(super::target32::target32_ir::KERNELS32);
}

/// The join test of the module text `ir` (rustc's kernels fixture).
fn joined(ir: &str) {
    let mut bases: Vec<(String, String)> = Vec::new();
    for l in ir.lines().filter(|l| l.starts_with("define ")) {
        let sym = symbol(l, "define");
        let b = base(ir, &sym, bases.len());
        if readers(&b, &sym) == (None, None) {
            bases.push((sym, b));
        }
        if bases.len() == 10 {
            break;
        }
    }
    assert_eq!(bases.len(), 10, "base modules both readers take");
    let of_kind = |text: &str, want: &str| -> Vec<usize> {
        let lines: Vec<&str> = text.lines().collect();
        (0..lines.len())
            .filter(|&k| kind(&lines, k) == Some(want))
            .collect()
    };
    let (mut refused, mut agreed, mut pairs) = (0, 0, 0);
    let (mut tight_pairs, mut tight_refused) = (0, 0);
    for ka in KINDS {
        for kb in KINDS {
            for (i, (sym, text)) in bases.iter().enumerate() {
                let lines: Vec<&str> = text.lines().collect();
                let a_at = of_kind(text, ka);
                let a = a_at[i % a_at.len()];
                let own: Vec<usize> = of_kind(text, kb).into_iter().filter(|&k| k != a).collect();
                let (b, removed) = match own.as_slice() {
                    [] => {
                        let next = &bases[(i + 1) % bases.len()].1;
                        let other: Vec<&str> = next.lines().collect();
                        let at = of_kind(next, kb);
                        (other[at[i % at.len()]].to_string(), None)
                    }
                    some => (
                        lines[some[i % some.len()]].to_string(),
                        Some(some[i % some.len()]),
                    ),
                };
                pairs += 1;
                let spaced = join(lines[a], &b);
                let tight = join_tight(lines[a], &b);
                tight_pairs += usize::from(tight.is_some());
                for (joined, drop_b) in [false, true].into_iter().flat_map(|d| {
                    [Some(spaced.clone()), tight.clone()]
                        .into_iter()
                        .flatten()
                        .map(move |j| (j, d))
                }) {
                    if drop_b && removed.is_none() {
                        continue;
                    }
                    let mut out: Vec<&str> = Vec::new();
                    for (k, l) in lines.iter().enumerate() {
                        match () {
                            _ if k == a => out.push(&joined),
                            _ if drop_b && Some(k) == removed => {}
                            _ => out.push(l),
                        }
                    }
                    let module = out.join("\n") + "\n";
                    let what = format!("{sym}: {ka} + {kb} (B removed: {drop_b}) `{joined}`");
                    let (l, c) = readers(&module, sym);
                    if matches!(ka, "blank" | "comment") || matches!(kb, "blank" | "comment") {
                        assert_eq!(l.is_none(), c.is_none(), "{what}: {l:?} / {c:?}");
                        agreed += 1;
                        continue;
                    }
                    let (Some(l), Some(c)) = (l, c) else {
                        panic!("{what}: read");
                    };
                    for e in [&l, &c] {
                        assert!(RULES.iter().any(|r| e.contains(r)), "{what}: {e}");
                        let at_a = format!("line {}: ", a + 1);
                        assert!(drop_b || e.contains(&at_a), "{what}: not at A: {e}");
                    }
                    refused += 1;
                    tight_refused += usize::from(Some(&joined) == tight.as_ref());
                }
            }
        }
    }
    println!("{pairs} pairs, {refused} joined modules refused by both, {agreed} read alike");
    println!(
        "{tight_pairs} pairs joined with no space too, {tight_refused} of those modules refused by both"
    );
    assert_eq!(pairs, KINDS.len() * KINDS.len() * 10);
}

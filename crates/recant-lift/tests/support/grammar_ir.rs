//! The line grammar's near misses and line mutants (#509), shared by the
//! lifter's `tests/grammar.rs` and recant-smt's `tests/certs/grammar.rs`.
//! Every near miss is the kernels fixture's IR (rustc's) with one line
//! changed, or one module line (or string) added; every line mutant is one
//! line of a function both readers take, changed by one token and printed
//! as LLVM prints it.

use super::edit::edited;

/// The `define` line marks of the functions the near misses change.
pub const AT: &str = "8chacha2013initial_state";
pub const QR: &str = "8chacha2013quarter_round";
pub const POT: &str = "5quant22rounding_divide_by_pot";

/// A near miss: what it is, the mark of the function read, its IR, and
/// the part of each reader's refusal that names the rule.
pub struct NearMiss {
    pub what: &'static str,
    pub at: &'static str,
    pub ir: String,
    pub want: &'static str,
}

/// The gate's refusals of a function line, the tail parser's, the module
/// text's (#509's review), and the name table's (#566).
pub const GATE: [&str; 14] = [
    "a line of no allowed shape",
    "a constant expression operand",
    "a name outside [-$._A-Za-z0-9]",
    "a line not as LLVM prints its tokens",
    "a character outside LLVM's tokens",
    "unclosed",
    "a `#` with no attribute group number",
    "text after a metadata attachment",
    "a byte outside the module alphabet",
    "a string that holds a raw newline",
    "a module line of no allowed kind",
    "not exactly one data layout, rustc's",
    "a name defined twice in the module",
    "a local name ",
];

/// The lines of the function whose `define` line holds `at`.
fn function<'t>(ir: &'t str, at: &str) -> Vec<&'t str> {
    let mut lines = ir
        .lines()
        .skip_while(|l| !(l.starts_with("define ") && l.contains(at)));
    let mut out: Vec<&str> = Vec::new();
    for l in lines.by_ref() {
        out.push(l);
        if l.starts_with('}') {
            break;
        }
    }
    out
}

/// The one global `@alloc_...` that the copies of `initial_state` read
/// (its 16 bytes `expand 32-byte k`).
pub fn sigma(ir: &str) -> String {
    let words = function(ir, AT).join(" ");
    let at = words.find("@alloc_").expect("the table of `initial_state`");
    let end = words[at..].find([',', ' ', ')']).expect("its end");
    words[at + 1..at + end].to_string()
}

/// The function a panic of `rounding_divide_by_pot` calls.
pub fn panic_callee(ir: &str) -> String {
    let line = function(ir, POT)
        .into_iter()
        .find(|l| l.starts_with("  tail call void @_"))
        .expect("a panic call");
    let rest = &line["  tail call void @".len()..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// `ir` with its one module line that starts with `head` changed by `f`.
pub fn module_edited(ir: &str, head: &str, f: impl Fn(&str) -> String) -> String {
    let hits = ir.lines().filter(|l| l.starts_with(head)).count();
    assert_eq!(hits, 1, "{head}");
    let mut out = String::with_capacity(ir.len() + 256);
    for l in ir.lines() {
        out.push_str(&if l.starts_with(head) {
            f(l)
        } else {
            l.to_string()
        });
        out.push('\n');
    }
    out
}

/// `ir` with `lines` put before its one line that starts with `head`.
fn before(ir: &str, head: &str, lines: &str) -> String {
    module_edited(ir, head, |l| format!("{lines}\n{l}"))
}

/// A string (of a global put before the line that starts with `head`)
/// that holds `inner` after a raw newline, then closes after `after`: the
/// readers' raw lines then hold `inner`'s lines (#503's fifth re-check).
fn in_string(ir: &str, head: &str, inner: &str, after: &str) -> String {
    let content = format!("x\n{inner}");
    let n = content.len() - after.len();
    let lines = format!("@alloc_probe = private unnamed_addr constant [{n} x i8] c\"{content}");
    before(ir, head, &lines)
}

/// #509's probes (`v07`, `a06`, `a07`, `e01`, `e03`, `d01`) and their
/// twins on `quarter_round` (untouched by the local arrays' pass), the
/// module-line near misses, each with the part of both readers' refusal.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let g = sigma(ir);
    let head = format!("@{g} = ");
    let qr = function(ir, QR).join("\n");
    let callee = panic_callee(ir);
    let declare = format!("declare void @{callee}(");
    let group = ir
        .lines()
        .find(|l| l.starts_with(&declare))
        .and_then(|l| l.rsplit(' ').next())
        .expect("the declaration's group")
        .to_string();
    let store = "store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx, align 4";
    let qr_store = "store i32 %_0.i13, ptr %_0, align 4";
    let shape = "a line of no allowed shape";
    let definition = "the definition of `@alloc_";
    let newline = "a string that holds a raw newline (rustc writes `\\0A`)";
    let sigma_line = |f: &dyn Fn(&str) -> String| module_edited(ir, &head, f);
    vec![
        NearMiss {
            what: "v07: two stores on one line",
            at: AT,
            ir: edited(
                ir,
                AT,
                store,
                &format!("{store} store i32 %counter, ptr %_0, align 4"),
            ),
            want: "a module line of no allowed kind",
        },
        NearMiss {
            what: "v07 in `quarter_round`: two stores on one line",
            at: QR,
            ir: edited(
                ir,
                QR,
                qr_store,
                &format!("{qr_store} store i32 %a, ptr %_0, align 4"),
            ),
            want: "a module line of no allowed kind",
        },
        NearMiss {
            what: "a06: a comma inside a string attribute (`noundef\"`)",
            at: AT,
            ir: edited(
                ir,
                AT,
                "i32 noundef %counter",
                "i32 noundef \"x\"=\"q %w, i32 noundef\" %counter",
            ),
            want: shape,
        },
        NearMiss {
            what: "a07: a comma inside a string attribute (a phantom parameter)",
            at: AT,
            ir: edited(
                ir,
                AT,
                "i32 noundef %counter",
                "i32 noundef \"x\"=\"q %w, i32 noundef \" %counter",
            ),
            want: shape,
        },
        NearMiss {
            what: "a07 in `quarter_round`",
            at: QR,
            ir: edited(
                ir,
                QR,
                "i32 noundef %a,",
                "i32 noundef \"x\"=\"q %w, i32 noundef \" %a,",
            ),
            want: shape,
        },
        NearMiss {
            what: "e01: a string holds a fake definition of the table",
            at: AT,
            ir: in_string(
                ir,
                &head,
                &format!(
                    "@{g} = private unnamed_addr constant [16 x i8] c\", section \"pwned\", align 4"
                ),
                "\", section \"pwned\", align 4",
            ),
            want: newline,
        },
        NearMiss {
            what: "e01 of an allowed shape: the fake definition is a table line",
            at: AT,
            ir: in_string(
                ir,
                &head,
                &format!(
                    "@{g} = private unnamed_addr constant [16 x i8] c\", section       \", align 4\n\", align 1"
                ),
                "\", section       \", align 4\n\", align 1",
            ),
            want: newline,
        },
        NearMiss {
            what: "e03: a string holds a fake `quarter_round` (rotate 16 to 15)",
            at: QR,
            ir: in_string(
                ir,
                "target datalayout",
                &format!("{}\n\", align 1", qr.replace("i32 16)", "i32 15)")),
                "\", align 1",
            ),
            want: newline,
        },
        NearMiss {
            what: "d01: a quoted name holding ` = ` in `quarter_round`",
            at: QR,
            ir: edited(
                ir,
                QR,
                "%_0.i13 = add i32 %_0.i17, %_0.i15",
                "%_0.i13 = add i32 %_0.i17, %_0.i15\n  %\"_0.i13 = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 0)\" = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 0)",
            ),
            want: "a name outside [-$._A-Za-z0-9]",
        },
        NearMiss {
            what: "the table `internal`",
            at: AT,
            ir: sigma_line(&|l| l.replace("= private unnamed_addr", "= internal unnamed_addr")),
            want: definition,
        },
        NearMiss {
            what: "the table `thread_local`",
            at: AT,
            ir: sigma_line(&|l| {
                l.replace("private unnamed_addr", "private thread_local unnamed_addr")
            }),
            want: definition,
        },
        NearMiss {
            what: "the table in `addrspace(1)`",
            at: AT,
            ir: sigma_line(&|l| {
                l.replace(
                    "unnamed_addr constant",
                    "unnamed_addr addrspace(1) constant",
                )
            }),
            want: definition,
        },
        NearMiss {
            what: "the table's `k` escaped (`\\6B`, which LLVM prints as `k`)",
            at: AT,
            ir: sigma_line(&|l| l.replace("32-byte k\"", "32-byte \\6B\"")),
            want: definition,
        },
        NearMiss {
            what: "the table `zeroinitializer`",
            at: AT,
            ir: sigma_line(&|l| l.replace("c\"expand 32-byte k\"", "zeroinitializer")),
            want: definition,
        },
        NearMiss {
            what: "a big-endian data layout",
            at: AT,
            ir: module_edited(ir, "target datalayout", |l| l.replace("= \"e-", "= \"E-")),
            want: "not exactly one data layout, rustc's",
        },
        NearMiss {
            what: "the panic's `declare` with one more attribute",
            at: POT,
            ir: module_edited(ir, &declare, |l| format!("{l} cold")),
            want: "the declaration of `@",
        },
        NearMiss {
            what: "the panic's attribute group with a string ` noreturn`",
            at: POT,
            ir: module_edited(ir, &format!("attributes {group} = "), |l| {
                l.replace(" }", " \"x\"=\" noreturn\" }")
            }),
            want: "the attribute group `#",
        },
    ]
}

/// A line's tokens as LLVM's lexer reads them, its comment and its
/// attachments cut (the real lines here have no quoted name or string).
pub fn tokens(line: &str) -> Vec<String> {
    let text = line.split(';').next().unwrap_or_default();
    let text = text.split(", !").next().unwrap_or_default().trim_end();
    let name = |c: char| c.is_ascii_alphanumeric() || "-$._".contains(c);
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    if !text.starts_with(' ') {
        let n = chars.iter().take_while(|c| name(**c)).count();
        if n > 0 && chars.get(n) == Some(&':') {
            out.push(chars[..=n].iter().collect());
            i = n + 1;
        }
    }
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        i += 1;
        let more = |i: &mut usize, ok: &dyn Fn(char) -> bool| {
            while *i < chars.len() && ok(chars[*i]) {
                *i += 1;
            }
        };
        match c {
            ' ' => continue,
            '%' | '@' | '!' => more(&mut i, &name),
            '#' => more(&mut i, &|c| c.is_ascii_alphanumeric() || c == '_'),
            '-' | '0'..='9' => more(&mut i, &|c| c.is_ascii_digit()),
            _ if c.is_ascii_alphabetic() || c == '_' => {
                more(&mut i, &|c| c.is_ascii_alphanumeric() || "_.".contains(c))
            }
            _ => {}
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

/// The constant-expression opcodes (LLVM prints ` (` after one).
const EXPRESSIONS: [&str; 4] = ["getelementptr", "inttoptr", "ptrtoint", "bitcast"];

/// `words` as LLVM prints them after `indent` (`spaced`: a phi's brackets).
pub fn printed(indent: &str, words: &[String], spaced: bool) -> String {
    let mut out = indent.to_string();
    for (k, w) in words.iter().enumerate() {
        let b = if k > 0 { words[k - 1].as_str() } else { "" };
        let word = b.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        let tight = k == 0
            || match w.as_str() {
                "(" if word => !EXPRESSIONS.contains(&b),
                "(" | ")" | "," => true,
                "]" => !spaced,
                _ if b == "(" => true,
                _ if b == "[" => !spaced,
                _ => false,
            };
        if !tight {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

/// What a line mutant does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// A token appended.
    Append,
    /// One token dropped.
    Drop,
    /// A value token swapped for `getelementptr inbounds (i8, ptr @g, i64 4)`.
    Expression,
    /// Two value tokens of different types swapped.
    Swap,
    /// The next line's instruction on the same line.
    Next,
}

/// A line mutant: the line (0-based in the module), the edit, its text,
/// and the token it dropped (`Edit::Drop`).
pub struct Mutant {
    pub line: usize,
    pub edit: Edit,
    pub text: String,
    pub dropped: String,
}

/// The type word before each value token of `words` (`[` for a phi's
/// value, `label` for a phi's block).
fn value_types(words: &[String]) -> Vec<(usize, String)> {
    let phi = words.iter().any(|w| w == "phi");
    let value = |w: &str| {
        w.starts_with(['%', '@'])
            || w.parse::<i64>().is_ok()
            || matches!(w, "true" | "false" | "poison")
    };
    let types = ["i1", "i8", "i16", "i32", "i64", "ptr", "label", "["];
    (1..words.len())
        .filter(|&k| value(&words[k]))
        .filter_map(|k| {
            let b = words[k - 1].as_str();
            match b {
                _ if types.contains(&b) => Some((k, b.to_string())),
                "," if phi && words.get(k + 1).is_some_and(|w| w == "]") => {
                    Some((k, "label".to_string()))
                }
                _ => None,
            }
        })
        .collect()
}

/// The module of the function `sym` of `ir` alone: the data layout, each
/// global, `declare` and attribute group it names, then its lines; and the
/// module line where its `define` is.
pub fn small(ir: &str, sym: &str) -> (String, usize) {
    let lines: Vec<&str> = ir.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(&format!("@{sym}(")))
        .expect("the function");
    let end = at
        + lines[at..]
            .iter()
            .position(|l| l.starts_with('}'))
            .expect("}");
    let body = &lines[at..=end];
    let mut module: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.starts_with("target datalayout"))
        .collect();
    let named: std::collections::BTreeSet<String> = body
        .iter()
        .flat_map(|l| tokens(l))
        .filter_map(|t| t.strip_prefix('@').map(str::to_string))
        .collect();
    for n in &named {
        for l in &lines {
            let declared = l.starts_with("declare ") && l.contains(&format!("@{n}("));
            if l.starts_with(&format!("@{n} = ")) || declared {
                module.push(*l);
            }
            if declared {
                for g in l.rsplit(')').next().unwrap_or_default().split(' ') {
                    let head = format!("attributes {g} = ");
                    let groups = lines
                        .iter()
                        .filter(|a| g.starts_with('#') && a.starts_with(&head));
                    module.extend(groups.copied());
                }
            }
        }
    }
    // each line once (two `declare`s may name one attribute group)
    let mut seen = std::collections::HashSet::new();
    module.retain(|l| seen.insert(*l));
    module.push("");
    let at = module.len();
    module.extend(body);
    (module.join("\n") + "\n", at)
}

/// The line mutants of the function at module line `at` of `module` (to
/// its `}`): each line with a token appended (`%x`, `0`), each token
/// dropped, each value swapped for a constant expression, each two values
/// of different types swapped, and an instruction with the next one on its
/// line; each printed as LLVM prints it.
pub fn line_mutants(module: &str, at: usize) -> Vec<Mutant> {
    let lines: Vec<&str> = module.lines().collect();
    let mut out = Vec::new();
    for k in at..lines.len() {
        let raw = lines[k];
        let w = tokens(raw);
        let indent = match (raw.starts_with(' '), w.first()) {
            (false, _) => "",
            (true, Some(t)) if t.starts_with("#dbg") => "    ",
            (true, _) => "  ",
        };
        let spaced = w.iter().any(|t| t == "phi");
        let mut add = |edit, words: Vec<String>, dropped: &str| {
            let text = match (words.is_empty(), indent) {
                (true, _) => String::new(),
                (false, i) => printed(i, &words, spaced),
            };
            out.push(Mutant {
                line: k,
                edit,
                text,
                dropped: dropped.to_string(),
            });
        };
        for extra in ["%x", "0"] {
            let mut words = w.clone();
            words.push(extra.to_string());
            add(Edit::Append, words, "");
        }
        for d in 0..w.len() {
            let mut words = w.clone();
            let gone = words.remove(d);
            add(Edit::Drop, words, &gone);
        }
        let types = value_types(&w);
        for (d, _) in &types {
            let expr = "getelementptr inbounds ( i8 , ptr @g , i64 4 )"
                .split(' ')
                .map(String::from);
            let words: Vec<String> = w[..*d]
                .iter()
                .cloned()
                .chain(expr)
                .chain(w[d + 1..].iter().cloned())
                .collect();
            add(Edit::Expression, words, "");
        }
        for (a, (i, ti)) in types.iter().enumerate() {
            for (j, tj) in &types[a + 1..] {
                if ti != tj && w[*i] != w[*j] {
                    let mut words = w.clone();
                    words.swap(*i, *j);
                    add(Edit::Swap, words, "");
                }
            }
        }
        let next = lines.get(k + 1).filter(|n| n.starts_with("  "));
        if let Some(next) = next.filter(|_| raw.starts_with("  ")) {
            let line = format!(
                "{} {}",
                printed(indent, &w, spaced),
                printed("", &tokens(next), spaced)
            );
            out.push(Mutant {
                line: k,
                edit: Edit::Next,
                text: line,
                dropped: String::new(),
            });
        }
        if lines[k].starts_with('}') {
            break;
        }
    }
    out
}

/// `module` with line `k` (0-based) set to `text`.
pub fn with_line(module: &str, k: usize, text: &str) -> String {
    let mut lines: Vec<&str> = module.lines().collect();
    lines[k] = text;
    lines.join("\n") + "\n"
}

/// The tokens whose drop leaves a line of an allowed shape that reads as
/// edited: a flag or an attribute of a production's explicit set (each
/// reader reads them by token), or the `tail` of a copy.
pub const OPTIONAL: [&str; 20] = [
    "nuw",
    "nsw",
    "exact",
    "disjoint",
    "samesign",
    "nneg",
    "noundef",
    "zeroext",
    "unnamed_addr",
    "dead_on_unwind",
    "noalias",
    "nofree",
    "nonnull",
    "writable",
    "readonly",
    "writeonly",
    "tail",
    "internal",
    "fastcc",
    "#",
];

//! Line-token lexer, printer, and single-token mutant generator (#509),
//! re-exported by `grammar_ir.rs`.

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
    let mut named: std::collections::BTreeSet<String> = body
        .iter()
        .flat_map(|l| tokens(l))
        .filter_map(|t| t.strip_prefix('@').map(str::to_string))
        .collect();
    let inner: Vec<String> = lines
        .iter()
        .filter(|l| named.iter().any(|n| l.starts_with(&format!("@{n} = "))))
        .flat_map(|l| tokens(l))
        .filter_map(|t| t.strip_prefix('@').map(str::to_string))
        .collect();
    named.extend(inner);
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
    for g in body
        .iter()
        .flat_map(|l| tokens(l))
        .filter(|t| t.len() > 1 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_digit()))
    {
        let head = format!("attributes {g} = ");
        module.extend(lines.iter().filter(|a| a.starts_with(&head)).copied());
    }
    // each line once (two `declare`s or `define` may name one attribute group)
    let mut seen = std::collections::HashSet::new();
    module.retain(|l| seen.insert(*l));
    let meta_defs: std::collections::BTreeMap<&str, (usize, &str)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with('!'))
        .filter_map(|(k, l)| {
            let (h, _) = meta_uncommented(l).split_once('=')?;
            let id = h.trim_end().strip_prefix('!')?;
            (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some((id, (k, *l)))
        })
        .collect();
    let mut work: Vec<&str> = module
        .iter()
        .chain(body.iter())
        .flat_map(|l| meta_refs(meta_uncommented(l)))
        .collect();
    let mut reached = std::collections::BTreeSet::new();
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = work.pop() {
        if visited.insert(id)
            && let Some(&(k, def)) = meta_defs.get(id)
        {
            reached.insert(k);
            work.extend(meta_refs(meta_uncommented(def)));
        }
    }
    module.push("");
    let at = module.len();
    module.extend(body);
    for k in reached {
        module.push(lines[k]);
    }
    (module.join("\n") + "\n", at)
}

fn meta_uncommented(raw: &str) -> &str {
    let mut q = false;
    for (i, b) in raw.bytes().enumerate() {
        if b == b'"' {
            q = !q;
        } else if !q && b == b';' {
            return &raw[..i];
        }
    }
    raw
}

fn meta_refs(code: &str) -> Vec<&str> {
    let b = code.as_bytes();
    let (mut out, mut q, mut i) = (Vec::new(), false, 0usize);
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
            i += 1;
        } else if !q && b[i] == b'!' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            let after = b.get(i + 1 + n).copied();
            if !after.is_some_and(|x| x.is_ascii_alphanumeric() || b"-$._\"".contains(&x)) {
                out.push(&code[i + 1..i + 1 + n]);
            }
            i += 1 + n;
        } else {
            i += 1;
        }
    }
    out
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
        // two integer literals are no swap of types: LLVM reads a literal
        // at the type before it, wrapped to its width (LLVM 23 reads
        // `i8 256, i32 0` as `i8 0, i32 0`, #991), so the swap is a change
        // of two constants (`sha256_rv32_near` pins `memset`'s)
        let literal = |k: usize| w[k].parse::<i64>().is_ok();
        for (a, (i, ti)) in types.iter().enumerate() {
            for (j, tj) in &types[a + 1..] {
                if ti != tj && w[*i] != w[*j] && !(literal(*i) && literal(*j)) {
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

//! The generator of `grammar.rs`: checks spec/lang/grammar.ebnf and writes
//! its productions as Rust data for the engine, with the terminal table and
//! a name for every terminal (PLAYBOOK §4: the grammar file is the one
//! authored source; `scripts/generate/all.sh` runs this).
//!
//! Checks: every production is defined once and every name it uses is
//! defined; every special sequence is one the engine knows; every
//! production is either syntactic (reached from `program` without entering
//! a token class) or lexical (reached from a token class or `layout`), not
//! both; and every terminal of the syntactic productions has a name: a
//! production whose whole body it is, or the terminal itself when it is a
//! lowercase word (a keyword, named `KW_<WORD>`); no two productions get one
//! Rust name; and the checks of [`crate::pegcheck`] for the PEG reading.

use crate::ebnf::{Expr, Production, parse};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// The start of the syntactic level.
const START: &str = "program";
/// The token classes: lexical productions the syntactic level reads as one
/// token each.
const CLASSES: [&str; 5] = [
    "identifier",
    "number",
    "string literal",
    "character literal",
    "byte string literal",
];
/// The lexical production the lexer skips before each token.
const LAYOUT: &str = "layout";

/// The special sequences and the engine's names for them.
const SPECIALS: [(&str, &str); 8] = [
    ("tab", "Tab"),
    ("line feed", "LineFeed"),
    ("carriage return", "CarriageReturn"),
    ("any character except a line end", "AnyExceptLineEnd"),
    ("keyword", "Keyword"),
    ("line boundary", "LineBoundary"),
    ("modern edition", "ModernEdition"),
    ("spatial edition", "SpatialEdition"),
];

/// The text of `grammar.rs` for the grammar `src`, read from `path` (named
/// in the GENERATED marker).
pub fn generate(src: &str, path: &str) -> Result<String, String> {
    let prods = parse(src)?;
    let mut by_name: BTreeMap<&str, &Production> = BTreeMap::new();
    for p in &prods {
        if by_name.insert(&p.name, p).is_some() {
            return Err(format!("line {}: {} is defined twice", p.line, p.name));
        }
    }
    for p in &prods {
        check_expr(&p.body, &by_name).map_err(|e| format!("line {}: {}: {e}", p.line, p.name))?;
    }
    for root in [START, LAYOUT].iter().chain(&CLASSES) {
        if !by_name.contains_key(root) {
            return Err(format!("the grammar has no production {root}"));
        }
    }
    let mut roots = vec![START];
    roots.extend(by_name.get("modern program").map(|_| "modern program"));
    let syntactic = reach(&by_name, &roots, &CLASSES);
    let lexical = reach(&by_name, &[&[LAYOUT], CLASSES.as_slice()].concat(), &[]);
    for p in &prods {
        match (
            syntactic.contains(p.name.as_str()),
            lexical.contains(p.name.as_str()),
        ) {
            (true, true) => return Err(format!("{} is used at both levels", p.name)),
            (false, false) => return Err(format!("{} is never used", p.name)),
            _ => {}
        }
    }
    crate::pegcheck::check(&prods, &by_name, &lexical)?;
    let mut rust_names = BTreeSet::new();
    for p in &prods {
        if !rust_names.insert(camel(&p.name)) || !rust_names.insert(upper(&p.name)) {
            return Err(format!(
                "{} gets the same Rust name as another production",
                p.name
            ));
        }
    }
    let mut terminals = BTreeSet::new();
    for p in prods.iter().filter(|p| syntactic.contains(p.name.as_str())) {
        collect_terms(&p.body, &mut terminals);
    }
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for p in prods.iter().filter(|p| syntactic.contains(p.name.as_str())) {
        if let Expr::Term(t) = &p.body {
            names.insert(t.clone(), upper(&p.name));
        }
    }
    for t in &terminals {
        if names.contains_key(t) {
            continue;
        }
        if !t.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(format!(
                "the terminal \"{t}\" needs a production of its own, to give it a name"
            ));
        }
        names.insert(t.clone(), format!("KW_{}", t.to_ascii_uppercase()));
    }
    let mut seen = BTreeSet::new();
    for n in names.values() {
        if !seen.insert(n) {
            return Err(format!("two terminals get the name {n}"));
        }
    }
    Ok(emit(&prods, &terminals, &names, path))
}

fn check_expr(e: &Expr, defs: &BTreeMap<&str, &Production>) -> Result<(), String> {
    match e {
        Expr::Seq(xs) | Expr::Alt(xs) => xs.iter().try_for_each(|x| check_expr(x, defs)),
        Expr::Opt(a) | Expr::Rep(a) => check_expr(a, defs),
        Expr::Except(a, b) => check_expr(a, defs).and(check_expr(b, defs)),
        Expr::Term(_) => Ok(()),
        Expr::Ref(n) if defs.contains_key(n.as_str()) => Ok(()),
        Expr::Ref(n) => Err(format!("{n} is not defined")),
        Expr::Special(s) if SPECIALS.iter().any(|(t, _)| t == s) => Ok(()),
        Expr::Special(s) => Err(format!("unknown special sequence ? {s} ?")),
    }
}

/// The productions reached from `roots`, not entering `stops`.
fn reach<'a>(
    defs: &BTreeMap<&'a str, &'a Production>,
    roots: &[&'a str],
    stops: &[&str],
) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<&str> = roots.to_vec();
    while let Some(n) = todo.pop() {
        if stops.contains(&n) || !seen.insert(n) {
            continue;
        }
        let mut refs = Vec::new();
        refs_of(&defs[n].body, &mut refs);
        todo.extend(
            refs.into_iter()
                .filter_map(|r| defs.get_key_value(r).map(|(k, _)| *k)),
        );
    }
    seen
}

fn refs_of<'e>(e: &'e Expr, out: &mut Vec<&'e str>) {
    match e {
        Expr::Seq(xs) | Expr::Alt(xs) => xs.iter().for_each(|x| refs_of(x, out)),
        Expr::Opt(a) | Expr::Rep(a) => refs_of(a, out),
        Expr::Except(a, b) => {
            refs_of(a, out);
            refs_of(b, out);
        }
        Expr::Ref(n) => out.push(n),
        Expr::Term(_) | Expr::Special(_) => {}
    }
}

fn collect_terms(e: &Expr, out: &mut BTreeSet<String>) {
    match e {
        Expr::Seq(xs) | Expr::Alt(xs) => xs.iter().for_each(|x| collect_terms(x, out)),
        Expr::Opt(a) | Expr::Rep(a) => collect_terms(a, out),
        Expr::Except(a, b) => {
            collect_terms(a, out);
            collect_terms(b, out);
        }
        Expr::Term(t) => {
            out.insert(t.clone());
        }
        Expr::Ref(_) | Expr::Special(_) => {}
    }
}

fn camel(name: &str) -> String {
    name.split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| {
                f.to_ascii_uppercase().to_string() + c.as_str()
            })
        })
        .collect()
}

fn upper(name: &str) -> String {
    name.replace(' ', "_").to_ascii_uppercase()
}

fn node(e: &Expr) -> String {
    let list = |xs: &[Expr]| xs.iter().map(node).collect::<Vec<_>>().join(", ");
    match e {
        Expr::Seq(xs) => format!("Node::Seq(&[{}])", list(xs)),
        Expr::Alt(xs) => format!("Node::Alt(&[{}])", list(xs)),
        Expr::Opt(a) => format!("Node::Opt(&{})", node(a)),
        Expr::Rep(a) => format!("Node::Rep(&{})", node(a)),
        Expr::Term(t) => format!("Node::Term({t:?})"),
        Expr::Ref(n) => format!("Node::Ref(Rule::{})", camel(n)),
        Expr::Except(a, b) => format!("Node::Except(&{}, &{})", node(a), node(b)),
        Expr::Special(s) => {
            let v = SPECIALS.iter().find(|(t, _)| t == s).map_or("", |(_, v)| v);
            format!("Node::Special(Special::{v})")
        }
    }
}

fn emit(
    prods: &[Production],
    terminals: &BTreeSet<String>,
    names: &BTreeMap<String, String>,
    path: &str,
) -> String {
    let mut o = String::new();
    let w = &mut o;
    let _ = writeln!(
        w,
        "// GENERATED from {path} by crates/recant-syntax (recant-grammar); do not edit"
    );
    let _ = writeln!(
        w,
        "//! The Recant grammar as data, generated from `{path}`: one [`Rule`]"
    );
    let _ = writeln!(
        w,
        "//! per production with its body, the terminals of the syntactic productions"
    );
    let _ = writeln!(
        w,
        "//! ([`TERMINALS`]) and a constant naming each of them.\n"
    );
    let _ = writeln!(w, "use crate::engine::{{Node, Special}};\n");
    let _ = writeln!(w, "/// A production of the grammar.");
    let _ = writeln!(
        w,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]"
    );
    let _ = writeln!(w, "pub enum Rule {{");
    for p in prods {
        let _ = writeln!(w, "    /// `{}`\n    {},", p.name, camel(&p.name));
    }
    let _ = writeln!(w, "}}\n\nimpl Rule {{");
    let _ = writeln!(
        w,
        "    /// Every production, in the order of the grammar file."
    );
    let _ = writeln!(w, "    pub const ALL: [Rule; {}] = [", prods.len());
    for p in prods {
        let _ = writeln!(w, "        Rule::{},", camel(&p.name));
    }
    let _ = writeln!(
        w,
        "    ];\n\n    /// The production's name in the grammar file."
    );
    let _ = writeln!(
        w,
        "    pub const fn name(self) -> &'static str {{\n        match self {{"
    );
    for p in prods {
        let _ = writeln!(w, "            Rule::{} => {:?},", camel(&p.name), p.name);
    }
    let _ = writeln!(w, "        }}\n    }}\n\n    /// The production's body.");
    let _ = writeln!(
        w,
        "    pub fn body(self) -> &'static Node {{\n        match self {{"
    );
    for p in prods {
        let _ = writeln!(
            w,
            "            Rule::{} => &BODY_{},",
            camel(&p.name),
            upper(&p.name)
        );
    }
    let _ = writeln!(
        w,
        "        }}\n    }}\n\n    /// The terminal that is the whole body of the production, if one is."
    );
    let _ = writeln!(
        w,
        "    pub const fn terminal(self) -> Option<&'static str> {{\n        match self {{"
    );
    for p in prods {
        if let Expr::Term(t) = &p.body {
            let _ = writeln!(w, "            Rule::{} => Some({t:?}),", camel(&p.name));
        }
    }
    let _ = writeln!(w, "            _ => None,\n        }}\n    }}\n}}\n");
    for p in prods {
        let _ = writeln!(
            w,
            "static BODY_{}: Node = {};",
            upper(&p.name),
            node(&p.body)
        );
    }
    let mut by_len: Vec<&String> = terminals.iter().collect();
    by_len.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    let _ = writeln!(
        w,
        "\n/// The terminals of the syntactic productions, longest first."
    );
    let _ = writeln!(w, "pub static TERMINALS: [&str; {}] = [", by_len.len());
    for t in by_len {
        let _ = writeln!(w, "    {t:?},");
    }
    let _ = writeln!(w, "];");
    for (t, n) in names {
        let _ = writeln!(w, "\n/// The terminal `{t}`.\npub const {n}: &str = {t:?};");
    }
    o
}

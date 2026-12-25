//! Where each lifted statement comes from (#266): the one statement of
//! the positions the lifter keeps.
//!
//! **A statement's span is the bytes of its LLVM instruction's line in the
//! `.ll` text** (the line without its line break): the lifted program's
//! source is the IR it was lifted from. An instruction's own steps (its
//! update, or a division's restoring steps and their undo) carry its line;
//! a phi's move on an edge, the phi's line; a branch's condition and its
//! `if`, and an in-place loop with its counter, the terminator's line; an
//! unrolled iteration's mark, the line of the first instruction of its
//! block; the copy of the result, the `ret` line; `main`'s name, the
//! `define` line. An `if`'s and a loop's conditions carry their
//! statement's line. The uncompute half keeps the span of the statement it
//! inverts. A statement the lifter builds from no instruction keeps the
//! empty span at 0, which names no line (byte 0 of the `.ll` begins its
//! `; ModuleID` comment, never an instruction).
//!
//! Spans are metadata: lowering puts none in R-MIR
//! (`recant_mir::lower::SourceMap` holds them apart) and the printer
//! writes none, so a position never changes a program, a certificate or
//! a count.
//!
//! **The Rust line** of an `.ll` line ([`rust_line`]) is read from its
//! `!dbg` attachment: the location's frames, the innermost first
//! (following `inlinedAt`), and the first frame whose file is outside the
//! Rust standard library (a `DIFile` whose directory starts with
//! `/rustc/`) and whose line is not 0 (a compiler-made location). Its file
//! is the `DIFile`'s `filename` with `.` and `..` resolved. IR built
//! without debug info has no `!dbg`: its statements name `.ll` lines only.

use recant_ast::ast::{Expr, Stmt, StmtKind};
use recant_ast::span::Span;
use std::collections::HashMap;

/// The byte span of each line of an IR text (index: line − 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Positions(Vec<Span>);

/// No positions: every statement keeps the empty span at 0.
pub static NONE: Positions = Positions(Vec::new());

impl Positions {
    /// The lines of `ir`.
    pub fn of(ir: &str) -> Positions {
        let mut spans = Vec::new();
        let mut at = 0;
        for l in ir.split_inclusive('\n') {
            let body = l.trim_end_matches(['\n', '\r']);
            spans.push(Span::new(at, at + body.len()));
            at += l.len();
        }
        Positions(spans)
    }

    pub(crate) fn from_spans(spans: Vec<Span>) -> Positions {
        Positions(spans)
    }

    /// The span of line `line` (1-based); the empty span at 0 when there
    /// is no such line.
    pub fn line(&self, line: usize) -> Span {
        let k = line.wrapping_sub(1);
        self.0.get(k).copied().unwrap_or_default()
    }

    /// `s` with line `line`'s span on it and on each statement inside it
    /// that has none yet (a statement inside keeps its own).
    pub fn place(&self, mut s: Stmt, line: usize) -> Stmt {
        self.fill(&mut s, self.line(line));
        s
    }

    /// [`Positions::place`] on each statement of `v`.
    pub fn place_all(&self, v: &mut [Stmt], line: usize) {
        let span = self.line(line);
        for s in v {
            self.fill(s, span);
        }
    }

    fn fill(&self, s: &mut Stmt, span: Span) {
        if s.span == Span::default() {
            s.span = span;
        }
        // lowering puts an `if`'s and a loop's control at their
        // conditions' spans (`recant_mir::lower::Src`)
        let mark = |e: &mut Expr| {
            if e.span == Span::default() {
                e.span = span;
            }
        };
        match &mut s.kind {
            StmtKind::If { c, t, f, d } => {
                mark(c);
                mark(d);
                t.iter_mut().chain(f).for_each(|x| self.fill(x, span));
            }
            StmtKind::Loop { a, b, r, c } => {
                mark(a);
                mark(c);
                b.iter_mut().chain(r).for_each(|x| self.fill(x, span));
            }
            _ => {}
        }
    }
}

/// A Rust source position: file and line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RustLine {
    /// The file, as the debug info names it, with `.` and `..` resolved.
    pub file: String,
    /// The line.
    pub line: u32,
}

impl std::fmt::Display for RustLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// The debug metadata of an IR text: each numbered node's text.
#[derive(Clone, Debug, Default)]
pub struct Debug<'a> {
    nodes: HashMap<&'a str, &'a str>,
    lines: Vec<&'a str>,
}

impl<'a> Debug<'a> {
    /// The metadata nodes and lines of `ir`.
    pub fn of(ir: &'a str) -> Debug<'a> {
        let lines: Vec<&str> = ir.lines().collect();
        let nodes = lines
            .iter()
            .filter_map(|l| l.strip_prefix('!')?.split_once(" = "))
            .collect();
        Debug { nodes, lines }
    }

    /// The Rust line of `.ll` line `line` (module doc), if it has one.
    pub fn rust_line(&self, line: usize) -> Option<RustLine> {
        let text = self.lines.get(line.wrapping_sub(1))?;
        let mut loc = attachment(text)?;
        // a chain of inlined frames is short; the bound stops a cycle
        for _ in 0..64 {
            let node = self.nodes.get(loc)?;
            let n: u32 = field(node, "line").and_then(|v| v.parse().ok())?;
            // a location's file is its scope's; a subprogram's (a
            // `define` line's attachment) its own
            let file = self.file(&format!("!{loc}"), 0);
            if let Some((dir, name)) = file.filter(|_| n != 0)
                && !dir.starts_with("/rustc/")
            {
                return Some(RustLine {
                    file: resolve(name),
                    line: n,
                });
            }
            loc = field(node, "inlinedAt")?.strip_prefix('!')?;
        }
        None
    }

    /// The crate root the IR was compiled from, from its compile unit's
    /// file (`DIFile(filename: "<root>/@/<cgu>", directory: ...)`); `None`
    /// without debug info.
    pub fn crate_root(&self) -> Option<std::path::PathBuf> {
        let unit = self
            .nodes
            .values()
            .find(|n| n.contains("!DICompileUnit("))?;
        let file = self.nodes.get(field(unit, "file")?.strip_prefix('!')?)?;
        let name = quoted(file, "filename")?;
        let root = name.split_once("/@/").map_or(name, |(r, _)| r);
        Some(std::path::Path::new(quoted(file, "directory")?).join(root))
    }

    /// The directory and file name of scope `s` (`!N`), from its own
    /// `file:` or its parent scope's.
    fn file(&self, s: &str, depth: u32) -> Option<(&'a str, &'a str)> {
        let node = self.nodes.get(s.strip_prefix('!')?)?;
        let f = match field(node, "file") {
            Some(f) => self.nodes.get(f.strip_prefix('!')?)?,
            None if depth < 64 => return self.file(field(node, "scope")?, depth + 1),
            None => return None,
        };
        Some((quoted(f, "directory")?, quoted(f, "filename")?))
    }
}

/// The node an instruction line's `!dbg` names (without the `!`).
fn attachment(text: &str) -> Option<&str> {
    let rest = &text[text.rfind("!dbg !")? + "!dbg !".len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The value of `name: v` in a metadata node (up to the next `,` or `)`).
fn field<'a>(node: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}: ");
    let at = node
        .match_indices(&key)
        .map(|(i, _)| i)
        .find(|i| *i == 0 || matches!(node.as_bytes()[i - 1], b'(' | b' '))?;
    let rest = &node[at + key.len()..];
    let end = rest.find([',', ')']).unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The string value of `name: "v"` in a metadata node.
fn quoted<'a>(node: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}: \"");
    let rest = &node[node.find(&key)? + key.len()..];
    Some(&rest[..rest.find('"')?])
}

/// `path` with `.` and `..` components resolved.
fn resolve(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for c in path.split('/') {
        match c {
            "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            _ => out.push(c),
        }
    }
    out.join("/")
}

//! The span of every node of every example is its source text: a name's
//! span is the name; a statement's or an expression's span parses back to
//! the same node, and a procedure's span, after the program's declarations,
//! to the same procedure; the program's span parses back to the program. Lines and columns agree with a count of the characters, for
//! every kind of line end.

use recant_ast::ast::{Expr, ExprKind, Name, Procedure, Program, Stmt, StmtKind, UpdateOp};
use recant_ast::span::{Lines, Pos, Span};
use recant_syntax::parse;
use std::path::PathBuf;

/// Every example: its file name and source.
fn examples() -> Vec<(String, String)> {
    // spec/lang/examples and its memory/ (#315)
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut out: Vec<(String, String)> = [dir.clone(), dir.join("memory")]
        .iter()
        .flat_map(|d| std::fs::read_dir(d).expect("spec/lang/examples exists"))
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            let src = std::fs::read_to_string(&p).expect("example is readable");
            (p.display().to_string(), src)
        })
        .collect();
    out.sort();
    assert!(out.len() >= 8, "the examples are there");
    out
}

/// Every name, statement and expression of a program.
#[derive(Default)]
struct Nodes<'a> {
    names: Vec<&'a Name>,
    stmts: Vec<&'a Stmt>,
    exprs: Vec<&'a Expr>,
}

impl<'a> Nodes<'a> {
    fn body(&mut self, b: &'a [Stmt]) {
        for s in b {
            self.stmts.push(s);
            match &s.kind {
                StmtKind::Skip => {}
                StmtKind::Update { x, e, .. } => {
                    self.names.push(x);
                    self.expr(e);
                }
                StmtKind::Swap(x, y) => self.names.extend([x, y]),
                StmtKind::Mem { x, e, .. } => {
                    self.names.push(x);
                    self.expr(e);
                }
                StmtKind::Park { x, .. }
                | StmtKind::Wake { x, .. }
                | StmtKind::Burn(x)
                | StmtKind::InExch(x)
                | StmtKind::InEnd(x)
                | StmtKind::OutCommit(x) => self.names.push(x),
                StmtKind::Call(p) | StmtKind::Uncall(p) => self.names.push(p),
                StmtKind::If {
                    c: a,
                    t: b,
                    f: r,
                    d: c,
                }
                | StmtKind::Loop { a, b, r, c } => {
                    self.expr(a);
                    self.body(b);
                    self.body(r);
                    self.expr(c);
                }
            }
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        self.exprs.push(e);
        match &e.kind {
            ExprKind::Lit(_) => {}
            ExprKind::Var(x) => self.names.push(x),
            ExprKind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
            ExprKind::Wide(_, args) => args.iter().for_each(|a| self.expr(a)),
        }
    }
}

fn reparse(src: &str) -> Program {
    parse(src).unwrap_or_else(|d| panic!("{src}\n{d:?}"))
}

/// The main body of a program that is `text` as one statement.
fn main_body(text: &str) -> Vec<Stmt> {
    let p = reparse(&format!("procedure main\n  {text}\n"));
    p.unspanned()
        .procs
        .into_iter()
        .flat_map(|q| q.body)
        .collect()
}

/// `s` in the span-free view.
fn unspanned_stmt(s: &Stmt) -> Stmt {
    let p = Program {
        vars: Vec::new(),
        procs: vec![Procedure {
            name: name("main"),
            body: vec![s.clone()],
            span: Span::default(),
        }],
        span: Span::default(),
    };
    p.unspanned().procs.remove(0).body.remove(0)
}

fn name(text: &str) -> Name {
    Name {
        text: text.to_string(),
        span: Span::default(),
    }
}

#[test]
fn every_span_is_its_source_text() {
    for (file, src) in examples() {
        let lines = Lines::new(&src);
        let p = reparse(&src);
        let flat = p.unspanned();
        assert_eq!(reparse(lines.text(p.span)).unspanned(), flat, "{file}");
        let mut n = Nodes::default();
        n.names.extend(&p.vars);
        let decls: Vec<&str> = p.vars.iter().map(|x| x.text.as_str()).collect();
        let decls = decls.join(" ");
        for (q, flat) in p.procs.iter().zip(&flat.procs) {
            n.names.push(&q.name);
            n.body(&q.body);
            let alone = reparse(&format!("{decls}\n\n{}", lines.text(q.span))).unspanned();
            assert_eq!(alone.procs, vec![flat.clone()], "{file}");
        }
        for x in &n.names {
            assert_eq!(lines.text(x.span), x.text, "{file}: {x:?}");
        }
        for s in &n.stmts {
            let text = lines.text(s.span);
            assert_eq!(main_body(text), vec![unspanned_stmt(s)], "{file}: {text:?}");
        }
        for e in &n.exprs {
            let text = lines.text(e.span);
            let update = Stmt {
                kind: StmtKind::Update {
                    op: UpdateOp::Add,
                    x: name("v"),
                    e: (*e).clone(),
                },
                span: Span::default(),
            };
            let got = main_body(&format!("v += {text}"));
            assert_eq!(got, vec![unspanned_stmt(&update)], "{file}: {text:?}");
        }
        assert!(n.stmts.len() > 1, "{file}");
    }
}

/// The line and column of every character, counted one by one.
fn count(src: &str) -> Vec<(usize, Pos)> {
    let (mut line, mut col) = (1, 1);
    let mut out = Vec::new();
    let mut it = src.char_indices().peekable();
    while let Some((b, c)) = it.next() {
        out.push((b, Pos { line, col }));
        let breaks = c == '\n' || (c == '\r' && it.peek().map(|&(_, d)| d) != Some('\n'));
        (line, col) = if breaks {
            (line + 1, 1)
        } else {
            (line, col + 1)
        };
    }
    out.push((src.len(), Pos { line, col }));
    out
}

#[test]
fn lines_and_columns_count_characters() {
    for (file, src) in examples() {
        let src = src + "// é and 字\n";
        for end in ["\n", "\r\n", "\r"] {
            let src = src.replace('\n', end);
            let lines = Lines::new(&src);
            for (b, pos) in count(&src) {
                assert_eq!(lines.pos(b), pos, "{file} {end:?} at {b}");
            }
        }
    }
}

/// An expression written in parentheses has them in its span (the
/// parentheses make no node of their own).
#[test]
fn parentheses_are_in_the_span() {
    let (_, src) = examples()
        .into_iter()
        .find(|(f, _)| f.ends_with("expressions.rc"))
        .expect("expressions.rc");
    let lines = Lines::new(&src);
    let p = reparse(&src);
    let mut n = Nodes::default();
    n.body(&p.procs[0].body);
    let texts: Vec<&str> = n.exprs.iter().map(|e| lines.text(e.span)).collect();
    for want in [
        "(x + y) ^ 0X0F0F0F0F",
        "(x + y)",
        "!(x == y)",
        "(x == y)",
        "x >> 3 << 3 == x & 0xfffffff8",
        "x >> 3 << 3",
        "x >> 3",
    ] {
        assert!(texts.contains(&want), "{want:?} in {texts:?}");
    }
    assert!(!texts.contains(&"x + y") && !texts.contains(&"x == y"));
}

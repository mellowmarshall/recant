//! Law L6, safe automatic uncomputation (#1067): `with s do b end` and its
//! `let` temporaries. The lowering is the hand-written `local ... delocal`
//! form exactly; the synthesized uncomputation is core.bend's `inv` of the
//! setup's core statements, checked here against an independent `inv` over
//! the AST for every statement kind a setup may hold; `let` scoping, typing
//! (`R-WF-027`) and the omitted `fi` (`R-WF-026`) interact as stated. The
//! refusals of `R-WF-028` are in `with_refusals.rs`.

use recant_syntax::ast::{Stmt, StmtKind, UpdateOp};
use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;
use recant_syntax::print::print;

/// The diagnostics of `src`, which must not check.
pub(crate) fn refused(src: &str) -> Vec<Diagnostic> {
    match parse_checked(src) {
        Ok(_) => panic!("checks, but should not:\n{src}"),
        Err(ds) => ds,
    }
}

/// The one diagnostic of `src`: its code, the source text of its span, and
/// its message.
pub(crate) fn one(src: &str) -> (Code, String, String) {
    let ds = refused(src);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    let d = &ds[0];
    (
        d.code,
        src[d.span.start..d.span.end].to_string(),
        d.message.clone(),
    )
}

/// `src` and `hand` check to the same tree (spans aside).
fn same(src: &str, hand: &str) {
    let a = parse_checked(src).unwrap_or_else(|e| panic!("{e:#?}\n{src}"));
    let b = parse_checked(hand).unwrap_or_else(|e| panic!("{e:#?}\n{hand}"));
    assert_eq!(a.unspanned(), b.unspanned(), "\n{src}\n---\n{hand}");
    assert_eq!(print(&a), print(&b));
}

#[test]
fn a_with_is_its_hand_written_local_form_exactly() {
    same(
        "a b out\nprocedure main\n  with let t = a * b do out ^= t end\n",
        "a b out\nprocedure main\n  local t = 0 do t ^= a * b; out ^= t; t ^= a * b delocal t = 0\n",
    );
    // two lets, the first outermost; the setup update between them is
    // inverted (rotl= to rotr=) and the sequence reversed
    same(
        "a b out\nprocedure main\n  with\n    let t = a + b;\n    t rotl= 3;\n    let u = t ^ a\n  do\n    out += u\n  end\n",
        "a b out\nprocedure main\n  local t = 0 do\n    local u = 0 do\n      t ^= a + b; t rotl= 3; u ^= t ^ a;\n      out += u;\n      u ^= t ^ a; t rotr= 3; t ^= a + b\n    delocal u = 0\n  delocal t = 0\n",
    );
    // a setup with no `let` adds no slot: s; b; inv(s)
    same(
        "a b out\nprocedure main\n  with a += b; a -= 1 do out ^= a end\n",
        "a b out\nprocedure main\n  a += b; a -= 1; out ^= a; a += 1; a -= b\n",
    );
    // a call and an uncall swap; a swap and an exclusive-or stay
    same(
        "a b c out\nprocedure p\n  c += a\nprocedure main\n  with call p; uncall p; a <=> b; c ^= b do out ^= c end\n",
        "a b c out\nprocedure p\n  c += a\nprocedure main\n  call p; uncall p; a <=> b; c ^= b; out ^= c; c ^= b; a <=> b; call p; uncall p\n",
    );
}

/// core.bend's `inv` (R-INV) on the AST, written apart from the reader's.
fn inv(s: &Stmt) -> Stmt {
    let seq = |b: &[Stmt]| b.iter().rev().map(inv).collect::<Vec<_>>();
    let kind = match &s.kind {
        StmtKind::Update { op, x, e } => StmtKind::Update {
            op: match op {
                UpdateOp::Add => UpdateOp::Sub,
                UpdateOp::Sub => UpdateOp::Add,
                UpdateOp::Xor => UpdateOp::Xor,
                UpdateOp::Rotl => UpdateOp::Rotr,
                UpdateOp::Rotr => UpdateOp::Rotl,
            },
            x: x.clone(),
            e: e.clone(),
        },
        StmtKind::If { c, t, f, d } => StmtKind::If {
            c: d.clone(),
            t: seq(t),
            f: seq(f),
            d: c.clone(),
        },
        StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
            a: c.clone(),
            b: seq(b),
            r: seq(r),
            c: a.clone(),
        },
        StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
        StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
        k => k.clone(),
    };
    Stmt { kind, span: s.span }
}

/// `setup` under one `let t`, with `decls`: the core statements of `main`
/// are `zero(t); t ^= 0; S; out ^= t; inv(S); t ^= 0; zero(t)`, with `inv`
/// core.bend's, and the inverse of `inv(S)` is `S` again.
fn inverse_is_exact(decls: &str, setup: &str) {
    let src = format!(
        "{decls}\nprocedure main\n  with\n    let t = 0;\n    {setup}\n  do\n    out ^= t\n  end\n"
    );
    let p = parse_checked(&src).unwrap_or_else(|e| panic!("{e:#?}\n{src}"));
    let main = p
        .procs
        .iter()
        .find(|q| q.name.text == "main")
        .expect("main");
    let b = &main.body;
    let n = (b.len() - 5) / 2;
    assert_eq!(b.len(), 2 * n + 5, "{src}");
    let s = &b[2..2 + n];
    assert!(
        matches!(&b[2 + n].kind, StmtKind::Update { x, .. } if x.text == "out"),
        "{src}"
    );
    let synthesized = &b[3 + n..3 + 2 * n];
    let want: Vec<Stmt> = s.iter().rev().map(inv).collect();
    assert_eq!(synthesized, &want[..], "{src}");
    let back: Vec<Stmt> = synthesized.iter().rev().map(inv).collect();
    assert_eq!(back, s, "{src}");
}

#[test]
fn the_synthesized_uncomputation_is_core_inv_for_every_statement_kind() {
    let scalars = "a b c out";
    for setup in [
        "t ^= a + b",
        "t += a; t -= b; t rotl= 3; t rotr= c",
        "t ^= a; t <=> c",
        "skip",
        "assert a == a",
        "if a == 0 then t += 1 else t += 2 fi t == 1",
        "if a then t += b fi",
        "if a then t += b else t -= b fi",
        "from t == 0 do t += 1 loop c += t until t == 3",
        "from t == 0 do t += 1 until t == b",
        "for i = 1 to 4 do t += i rof",
        "local w = a do t ^= w delocal w = a",
        "with let u = a do t ^= u end",
        "with let u = a; with let v = u + b do t += v end do c += u end",
    ] {
        inverse_is_exact(scalars, setup);
    }
    let procs = "a b c out\nprocedure p\n  c += a\nprocedure q(x, y)\n  y ^= x";
    for setup in ["call p", "uncall p", "call q(a, t); uncall q(b, t)"] {
        inverse_is_exact(procs, setup);
    }
    let arrays = "a b out\narray v[4]";
    for setup in ["t <=> v[a]", "t ^= v[1]", "v[2] += a; v[3] rotl= b"] {
        inverse_is_exact(arrays, setup);
    }
    inverse_is_exact("a b out", "t <=> m[a]; t ^= m[b]");
    let structs = "struct P { x, y }\nstruct P s\nout";
    inverse_is_exact(structs, "t += s.x; s.y ^= t; t <=> s.x");
}

#[test]
fn a_let_is_scoped_to_its_with_and_new_in_its_scope() {
    // out of scope after `end`
    let (code, at, msg) =
        one("a out\nprocedure main\n  with let t = a do out ^= t end;\n  out += t\n");
    assert_eq!((code, at.as_str()), (Code::Undeclared, "t"));
    assert!(msg.contains("it names a local"), "{msg}");
    // a declared name, an enclosing local, an earlier let
    let (code, at, msg) = one("a out\nprocedure main\n  with let a = 1 do out ^= a end\n");
    assert_eq!((code, at.as_str()), (Code::Shadow, "a"));
    assert_eq!(
        msg,
        "`let` temporary `a` has the name of a declared variable"
    );
    let (code, _, msg) = one(
        "a out\nprocedure main\n  local w = 1 do\n    with let w = a do out ^= w end\n  delocal w = 1\n",
    );
    assert_eq!(code, Code::Shadow);
    assert_eq!(
        msg,
        "`let` temporary `w` has the name of a local of an enclosing scope"
    );
    let (code, _, _) = one("a out\nprocedure main\n  with let t = a; let t = 1 do out ^= t end\n");
    assert_eq!(code, Code::Shadow);
    // e reads neither x nor a later let
    let (code, at, _) = one("a out\nprocedure main\n  with let t = t + a do out ^= t end\n");
    assert_eq!((code, at.as_str()), (Code::Undeclared, "t"));
    let (code, at, _) = one("a out\nprocedure main\n  with let t = u; let u = a do out ^= t end\n");
    assert_eq!((code, at.as_str()), (Code::Undeclared, "u"));
    // two withs in sequence may reuse a name: each let is gone at its end
    parse_checked(
        "a out\nprocedure main\n  with let t = a do out ^= t end;\n  with let t = a do out ^= t end\n",
    )
    .expect("sequential withs reuse a let name");
}

#[test]
fn a_let_stands_only_at_the_top_level_of_a_with_setup() {
    let msg = "a `let` temporary stands only at the top level of a `with` setup: `with let x = e do ... end` (use `local x = e do ... delocal x = d` elsewhere)";
    for (src, at) in [
        ("a out\nprocedure main\n  let t = a\n", "let t = a"),
        (
            "a out\nprocedure main\n  with a += 1 do let t = a end\n",
            "let t = a",
        ),
        (
            "a out\nprocedure main\n  with if a then let t = 1 fi do out += a end\n",
            "let t = 1",
        ),
    ] {
        let ds = refused(src);
        let d = ds
            .iter()
            .find(|d| d.code == Code::Syntax)
            .expect("R-SYN-001");
        assert_eq!(&src[d.span.start..d.span.end], at, "{src}");
        assert_eq!(d.message, msg);
    }
    // the keywords are not names
    for kw in ["with", "let", "end"] {
        let src = format!("{kw} x\nprocedure main\n  x += 1\n");
        assert!(refused(&src).iter().all(|d| d.code == Code::Syntax), "{kw}");
    }
}

#[test]
fn a_typed_let_is_checked_as_a_typed_local() {
    parse_checked(
        "u8 a\nu8 b\nu8 out\nbool f\nprocedure main\n  with let t: u8 = a + b; let g: bool = a < b do out ^= t; f ^= g end\n",
    )
    .expect("typed lets check");
    // an untyped let takes its expression's type
    parse_checked("u16 a\nu16 out\nprocedure main\n  with let t = a + 1 do out ^= t end\n")
        .expect("inferred u16");
    for (src, at, msg) in [
        (
            "u8 out\nprocedure main\n  with let t: u8 = 300 do out ^= t end\n",
            "300",
            "300",
        ),
        (
            "a b\nbool f\nprocedure main\n  with let g: bool = a + b do f ^= g end\n",
            "a + b",
            "expected `bool`, found `word`",
        ),
        (
            "u16 a\nu8 out\nprocedure main\n  with let t = a do out ^= t end\n",
            "out ^= t",
            "u8",
        ),
    ] {
        let ds = refused(src);
        let d = (ds.iter().find(|d| d.code == Code::TypeMismatch)).expect("R-WF-027");
        assert_eq!(&src[d.span.start..d.span.end], at, "{src}");
        assert!(d.message.contains(msg), "{}: {src}", d.message);
    }
}

#[test]
fn a_with_in_an_if_with_omitted_fi_reuses_the_condition_when_it_may() {
    // the setup reads a and b and writes only t: the condition on a holds
    let ok =
        "a b out\nprocedure main\n  if a == 1 then\n    with let t = a + b do out ^= t end\n  fi\n";
    let hand = "a b out\nprocedure main\n  if a == 1 then\n    local t = 0 do t ^= a + b; out ^= t; t ^= a + b delocal t = 0\n  fi a == 1\n";
    same(ok, hand);
    // the body writes out, which the condition reads
    let (code, _, msg) = one(
        "a b out\nprocedure main\n  if out == 0 then\n    with let t = a + b do out ^= t end\n  fi\n",
    );
    assert_eq!(code, Code::IfConditionWrite);
    assert!(msg.contains("`out` is modified"), "{msg}");
}

#[test]
fn a_broken_setup_statement_recovers_at_do_and_the_body_is_still_read() {
    let src = "a out\nprocedure main\n  with a += do out += ; skip end;\n  out ^= )\n";
    let ds = refused(src);
    assert!(ds.iter().all(|d| d.code == Code::Syntax), "{ds:#?}");
    let at: Vec<&str> = ds.iter().map(|d| &src[d.span.start..d.span.end]).collect();
    assert_eq!(at, ["do", ";", ")"], "{ds:#?}");
}

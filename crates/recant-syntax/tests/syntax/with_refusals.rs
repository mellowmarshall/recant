//! `R-WF-028` `with-uncompute` (Law L6, #1067): every way a `with` cannot
//! be uncomputed automatically is refused, with the span of the statement
//! at fault and the location named; and what L6 allows is accepted. Rule A:
//! no `burn`, `park`, `parkz`, `wake` or `wakez` in the setup, directly or
//! through a `call`/`uncall`. Rule B: the body writes nothing the setup
//! reads or writes (variables, `let` temporaries, enclosing locals, struct
//! fields, arrays, data memory), directly or through a `call`/`uncall`.

use crate::with_uncompute::{one, refused};
use recant_syntax::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};

const DISJOINT: &str =
    "(L6 Bennett disjointness; the body may read the setup's words, and write only others)";

/// `src` is refused with one `R-WF-028` at `at`: the body writes `what`,
/// which the setup `how` (`reads` or `writes`).
fn body_writes(src: &str, at: &str, what: &str, how: &str) {
    let (code, got_at, msg) = one(src);
    assert_eq!(code, Code::WithUncompute, "{msg}\n{src}");
    assert_eq!(got_at, at, "{src}");
    assert_eq!(
        msg,
        format!(
            "the body of this `with` writes {what}, which its setup {how}: the synthesized uncomputation would not restore it {DISJOINT}"
        ),
        "{src}"
    );
}

/// `src` is refused with one `R-WF-028` at `at` for the irreversible
/// statement `what`, run by procedure `via` when there is one.
fn irreversible(src: &str, at: &str, what: &str, via: Option<&str>) {
    let (code, got_at, msg) = one(src);
    assert_eq!(code, Code::WithUncompute, "{msg}\n{src}");
    assert_eq!(got_at, at, "{src}");
    let why = "the setup must be reversible computation, as the reader runs its exact inverse after the body (L6)";
    let want = match via {
        None => format!("`{what}` in the setup of a `with` cannot be uncomputed: {why}"),
        Some(p) => format!("the setup of this `with` calls `{p}`, which runs `{what}`: {why}"),
    };
    assert_eq!(msg, want, "{src}");
}

fn accepted(src: &str) {
    parse_checked(src).unwrap_or_else(|e| panic!("{e:#?}\n{src}"));
}

#[test]
fn the_body_may_read_the_setup_and_write_only_other_words() {
    let decl = "a b out";
    accepted(&format!(
        "{decl}\nprocedure main\n  with let t = a * b do out ^= t end\n"
    ));
    body_writes(
        &format!("{decl}\nprocedure main\n  with let t = a * b do t += 1; out ^= t end\n"),
        "t += 1",
        "`let` temporary `t`",
        "writes",
    );
    body_writes(
        &format!("{decl}\nprocedure main\n  with let t = a * b do a += 1; out ^= t end\n"),
        "a += 1",
        "`a`",
        "reads",
    );
    body_writes(
        &format!("{decl}\nprocedure main\n  with a += b do out ^= a; a <=> out end\n"),
        "a <=> out",
        "`a`",
        "writes",
    );
    // an enclosing local the setup reads
    body_writes(
        "a out\nprocedure main\n  local w = 1 do\n    with let t = w do w += a; out ^= t end\n  delocal w = 1\n",
        "w += a",
        "local `w`",
        "reads",
    );
    // a nested write in the body is found where it is
    body_writes(
        &format!(
            "{decl}\nprocedure main\n  with let t = a do\n    if out == 0 then a += t fi out == 0;\n    out ^= t\n  end\n"
        ),
        "a += t",
        "`a`",
        "reads",
    );
}

#[test]
fn struct_fields_count_one_by_one() {
    let decl = "struct P { x, y }\nstruct P s\nout";
    accepted(&format!(
        "{decl}\nprocedure main\n  with let t = s.x do s.y += t end\n"
    ));
    body_writes(
        &format!("{decl}\nprocedure main\n  with let t = s.x do s.x += 1; out ^= t end\n"),
        "s.x += 1",
        "`s.x`",
        "reads",
    );
    // a struct parameter's field, through a call: field by field
    let procs = "struct P { x, y }\nstruct P s\nout\nprocedure bump_y(struct P r)\n  r.y += 1\nprocedure bump_x(struct P r)\n  r.x += 1";
    accepted(&format!(
        "{procs}\nprocedure main\n  with let t = s.x do call bump_y(s); out ^= t end\n"
    ));
    body_writes(
        &format!("{procs}\nprocedure main\n  with let t = s.x do call bump_x(s); out ^= t end\n"),
        "call bump_x(s)",
        "`s.x`",
        "reads",
    );
}

#[test]
fn arrays_and_data_memory_count_whole() {
    let decl = "i out\narray v[4]\narray w[4]";
    accepted(&format!(
        "{decl}\nprocedure main\n  with let t = 0; t ^= v[i] do w[0] += t end\n"
    ));
    body_writes(
        &format!("{decl}\nprocedure main\n  with let t = 0; t ^= v[i] do v[3] += t end\n"),
        "v[3] += t",
        "`v`",
        "reads",
    );
    body_writes(
        &format!(
            "{decl}\nprocedure main\n  with let t = 0; t <=> v[i] do out ^= t; out <=> v[0] end\n"
        ),
        "out <=> v[0]",
        "`v`",
        "writes",
    );
    // the body may read the array the setup changed
    accepted(&format!(
        "{decl}\nprocedure main\n  with let t = 0; t <=> v[i] do out ^= v[0] end\n"
    ));
    body_writes(
        "i out\nprocedure main\n  with let t = 0; t ^= m[i] do out <=> m[1] end\n",
        "out <=> m[1]",
        "data memory `m`",
        "reads",
    );
    accepted("i out\nprocedure main\n  with let t = 0; t ^= m[i] do out ^= m[1] end\n");
}

#[test]
fn writes_through_calls_and_uncalls_count_transitively() {
    let procs = "a b g out\nprocedure inc(x)\n  x += 1\nprocedure touch_g\n  g += 1\nprocedure via\n  call touch_g";
    body_writes(
        &format!("{procs}\nprocedure main\n  with let t = a do call inc(a); out ^= t end\n"),
        "call inc(a)",
        "`a`",
        "reads",
    );
    body_writes(
        &format!("{procs}\nprocedure main\n  with let t = g do uncall via; out ^= t end\n"),
        "uncall via",
        "`g`",
        "reads",
    );
    // a setup that writes through a call, a body that writes it directly
    body_writes(
        &format!("{procs}\nprocedure main\n  with call inc(b) do b += a end\n"),
        "b += a",
        "`b`",
        "writes",
    );
    accepted(&format!(
        "{procs}\nprocedure main\n  with let t = a do call inc(b); out ^= t end\n"
    ));
}

#[test]
fn locals_scoped_inside_the_setup_or_the_body_or_a_callee_do_not_count() {
    // a for index and a local inside the setup, a local inside the body
    accepted(
        "a out\nprocedure main\n  with\n    let t = 0;\n    for i = 1 to 3 do t += i rof;\n    local w = a do t ^= w delocal w = a\n  do\n    local u = t do out ^= u delocal u = t\n  end\n",
    );
    // a helper with a local, called by both the setup and the body
    accepted(
        "a b out\nprocedure sq(x, y)\n  local s = x do y += s * s delocal s = x\nprocedure main\n  with let t = 0; call sq(a, t) do call sq(t, out) end\n",
    );
    // a nested with's own lets are its own; its body may write the outer
    // body's free words
    accepted(
        "a b out\nprocedure main\n  with let t = a do\n    with let u = t + b do out ^= u end\n  end\n",
    );
}

#[test]
fn a_nested_with_body_that_writes_an_outer_let_is_refused_by_the_outer() {
    body_writes(
        "a b out\nprocedure main\n  with let t = a do\n    with let u = b do t += u end;\n    out ^= t\n  end\n",
        "t += u",
        "`let` temporary `t`",
        "writes",
    );
}

#[test]
fn the_setup_may_not_burn_park_or_wake() {
    let decl = "a b out";
    for (stmt, what) in [
        ("burn b", "burn"),
        ("park b", "park"),
        ("parkz b", "parkz"),
        ("wake b", "wake"),
        ("wakez b", "wakez"),
    ] {
        irreversible(
            &format!("{decl}\nprocedure main\n  with let t = a; {stmt} do out ^= t end\n"),
            stmt,
            what,
            None,
        );
    }
    // through a call and through an uncall of a procedure that calls one
    let procs = "a b out\nprocedure drop(x)\n  burn x\nprocedure rest\n  park b; wake b\nprocedure outer\n  call rest";
    irreversible(
        &format!("{procs}\nprocedure main\n  with let t = a; call drop(b) do out ^= t end\n"),
        "call drop(b)",
        "burn",
        Some("drop"),
    );
    irreversible(
        &format!("{procs}\nprocedure main\n  with let t = a; uncall outer do out ^= t end\n"),
        "uncall outer",
        "park",
        Some("outer"),
    );
    // the body may burn, park and wake words of its own
    accepted("a b out\nprocedure main\n  with let t = a do out ^= t; park b; wake b end\n");
}

#[test]
fn every_with_of_a_procedure_is_checked_and_each_fault_reported() {
    let src = "a b c out\nprocedure main\n  with let t = a do a += 1; b += t end;\n  with let u = c; burn b do c ^= 1 end\n";
    let ds = refused(src);
    let got: Vec<(Code, &str)> = (ds.iter())
        .map(|d| (d.code, &src[d.span.start..d.span.end]))
        .collect();
    assert_eq!(
        got,
        [
            (Code::WithUncompute, "a += 1"),
            (Code::WithUncompute, "burn b"),
            (Code::WithUncompute, "c ^= 1"),
        ]
    );
}

#[test]
fn an_imported_procedures_with_is_checked_in_its_own_file() {
    let dir = std::env::temp_dir().join(format!("recant-with-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let lib = dir.join("lib.rc");
    std::fs::write(
        &lib,
        "x\nprocedure f(a, out)\n  with let t = a do a += 1; out ^= t end\nprocedure main\n  skip\n",
    )
    .expect("lib.rc");
    let root = dir.join("root.rc");
    let src = "import \"lib.rc\"\np q\nprocedure main\n  call f(p, q)\n";
    std::fs::write(&root, src).expect("root.rc");
    let ds = parse_file_checked(&root, src).expect_err("refused");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert_eq!(ds[0].code, Code::WithUncompute);
    assert!(ds[0].message.contains("lib.rc"), "{}", ds[0].message);
    assert!(ds[0].message.contains("writes `a`"), "{}", ds[0].message);
}

#[test]
fn deeply_nested_with_setups_are_bounded_with_too_deep() {
    let mut body = String::from("x += 1");
    for _ in 0..16 {
        body = format!("with {body} do skip end");
    }
    let src = format!("x\nprocedure main\n  {body}\n");
    let ds = parse_checked(&src).expect_err("exponential nested with refused");
    assert_eq!(ds[0].code, Code::TooDeep, "{ds:?}");

    let lets: String = (0..820)
        .map(|i| format!("let t{i} = x"))
        .collect::<Vec<_>>()
        .join("; ");
    let src = format!("x\nprocedure main\n  with {lets} do skip end\n");
    let ds = parse_checked(&src).expect_err("820 let bindings exceed expanded cap");
    assert_eq!(ds[0].code, Code::TooDeep, "{ds:?}");
}

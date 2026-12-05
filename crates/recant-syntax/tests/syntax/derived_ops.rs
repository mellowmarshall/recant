//! The derived expression operators of issue #1054: `!=`, `>`, `<=`,
//! `>=`, `&&`, `||` and the unary `-`. Each reads to exactly the core
//! operators spec/lang/README.md (Expressions) states, in a statement and
//! in a contract clause; the lexer takes the longest token (`-=` stays an
//! update, `>=$` stays signed); precedence and non-chaining are the
//! grammar's; the printer writes core operators back; and on the corner
//! words every form evaluates (core.bend `eval` on the clause terms) to
//! the u32 / two's-complement result. The runs on R-MIR and PISA-T, both
//! ways, are recant-cli's `tests/cli/derived_ops.rs`.

use recant_syntax::contracts;

use recant_ast::contracts::Words;
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::parse;
use recant_syntax::parse_checked;
use recant_syntax::print::print;

/// The corner words of #1054.
const CORNERS: [u32; 5] = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];

fn program(stmt: &str) -> String {
    format!("x s y\nprocedure main\n  {stmt}\n")
}

fn tree(stmt: &str) -> recant_ast::ast::Program {
    parse_checked(&program(stmt))
        .unwrap_or_else(|d| panic!("{stmt}: {d:?}"))
        .unspanned()
}

fn core(stmt: &str) -> String {
    let p = parse(&program(stmt)).unwrap_or_else(|d| panic!("{stmt}: {d:?}"));
    lower(&p).unwrap_or_else(|d| panic!("{stmt}: {d:?}")).prog
}

#[test]
fn each_derived_operator_reads_to_its_stated_core_operators() {
    let cases = [
        ("y ^= x != s", "y ^= !(x == s)"),
        ("y ^= x > s", "y ^= s < x"),
        ("y ^= x <= s", "y ^= !(s < x)"),
        ("y ^= x >= s", "y ^= !(x < s)"),
        // neither operand 0 or 1: `||` uses `!!(a | b)`, `&&` uses De Morgan
        ("y ^= x || s", "y ^= !!(x | s)"),
        ("y ^= x && s", "y ^= !(!x | !s)"),
        // both 0 or 1 already: the bitwise operator, as written by hand
        ("y ^= x == 1 && s < 3", "y ^= (x == 1) & (s < 3)"),
        ("y ^= x != 1 || !s", "y ^= !(x == 1) | !s"),
        ("y ^= (x < s || s < x) && 1", "y ^= ((x < s) | (s < x)) & 1"),
        // one is: the other made 0 or 1
        ("y ^= x || s == 0", "y ^= !!x | (s == 0)"),
        ("y ^= x == 0 && s + 1", "y ^= (x == 0) & !!(s + 1)"),
        // literals fold
        ("y ^= 3 && 0", "y ^= 0"),
        ("y ^= 0 || 7", "y ^= 1"),
        // unary minus: 0 - e, a literal folded
        ("y ^= -x", "y ^= 0 - x"),
        ("y ^= -5", "y ^= 4294967291"),
        ("y ^= -0x80000000", "y ^= 0x80000000"),
        ("y ^= -(2 + 3)", "y ^= 0 - (2 + 3)"),
        ("y ^= - -x", "y ^= 0 - (0 - x)"),
        ("y ^= x - -1", "y ^= x - 4294967295"),
        ("y ^= x--1", "y ^= x - 4294967295"),
        ("y ^= -x * s", "y ^= (0 - x) * s"),
        ("y ^= -x << 2", "y ^= (0 - x) << 2"),
        ("y ^= !-x", "y ^= !(0 - x)"),
        ("y += -1", "y += 4294967295"),
        ("y+=-1", "y += 4294967295"),
        // `-=` is still the subtract update
        ("y -= 1", "y -= 1"),
        ("y-=x", "y -= x"),
        // precedence: comparisons above `&&` above `||`
        (
            "y ^= x < s && s != 0 || x == 7",
            "y ^= ((x < s) & !(s == 0)) | (x == 7)",
        ),
        ("y ^= x | s == 0", "y ^= (x | s) == 0"),
        ("y ^= x || s && 0 < x", "y ^= x || (s && (0 < x))"),
        // the longest token: `>=$` is signed, `>=` unsigned
        ("y ^= x>=$s", "y ^= !((x ^ 0x80000000) < (s ^ 0x80000000))"),
        ("y ^= x>=s", "y ^= !(x < s)"),
        ("y ^= x<=s", "y ^= !(s < x)"),
        ("y ^= x!=s", "y ^= !(x == s)"),
        ("y ^= x&&s", "y ^= !(!x | !s)"),
        ("y ^= x||s", "y ^= !!(x | s)"),
    ];
    for (form, written) in cases {
        assert_eq!(tree(form), tree(written), "{form}");
        assert_eq!(core(form), core(written), "{form}");
    }
    assert_eq!(
        core("y ^= x != s"),
        "SUpd{OXor{}, 2n, ENot{EEq{EVar{0n}, EVar{1n}}}}"
    );
    assert_eq!(
        core("y ^= -x"),
        "SUpd{OXor{}, 2n, ESub{ELit{lit(0)}, EVar{0n}}}"
    );
}

/// The single diagnostic of [`program`]`(stmt)`.
fn refused(stmt: &str) -> (Code, String) {
    let ds = parse_checked(&program(stmt)).expect_err("refused");
    assert_eq!(ds.len(), 1, "{stmt}: {ds:?}");
    (ds[0].code, ds[0].message.clone())
}

#[test]
fn near_misses_of_the_derived_operators_are_refused() {
    // comparisons do not chain, old or new
    for stmt in ["y ^= x != s != y", "y ^= x <= s >= y", "y ^= x > s == 1"] {
        let (code, m) = refused(stmt);
        assert_eq!(code, Code::Syntax, "{stmt}: {m}");
    }
    // `& &` and `| |` are two operators, not `&&` and `||`
    for stmt in ["y ^= x & & s", "y ^= x | | s"] {
        assert_eq!(refused(stmt).0, Code::Syntax, "{stmt}");
    }
    // a prefix `-` needs an operand; an update operator is not an operand
    assert_eq!(refused("y ^= x -").0, Code::Syntax);
    assert_eq!(refused("y -= -= x").0, Code::Syntax);
    // an operand that names the updated word is refused, as for `<`
    assert_eq!(refused("y ^= y != x").0, Code::SelfUpdate);
    assert_eq!(refused("y ^= -y").0, Code::SelfUpdate);
    assert_eq!(refused("y ^= x || y").0, Code::SelfUpdate);
}

#[test]
fn printing_gives_the_core_operators_back() {
    let src = program("y ^= -x != s && x <= 3 || s >= x");
    let p = parse_checked(&src).expect("checks");
    let text = print(&p);
    for derived in ["!=", "&&", "||", "<=", ">="] {
        assert!(!text.contains(derived), "{derived}: {text}");
    }
    let again = parse_checked(&text).expect("the printed program checks");
    assert_eq!(again.unspanned(), p.unspanned(), "{text}");
    assert_eq!(print(&again), text);
}

/// A form and its model.
type Form = (&'static str, fn(u32, u32) -> u32);

/// The derived forms of `a` and `b`, each with its u32 model (`main`
/// states one `ensures w_k == form_k` per form).
const FORMS: [Form; 9] = [
    ("a != b", |a, b| u32::from(a != b)),
    ("a > b", |a, b| u32::from(a > b)),
    ("a <= b", |a, b| u32::from(a <= b)),
    ("a >= b", |a, b| u32::from(a >= b)),
    ("a || b", |a, b| u32::from(a != 0 || b != 0)),
    ("a && b", |a, b| u32::from(a != 0 && b != 0)),
    ("-a", |a, _| a.wrapping_neg()),
    ("a - -b", |a, b| a.wrapping_add(b)),
    (
        "(a > b || a == b) && !(a < b) && (a >= b) == !(a < b)",
        |a, b| u32::from(a >= b),
    ),
];

#[test]
fn derived_forms_in_clauses_evaluate_to_the_u32_results_on_every_corner() {
    let mut src = String::from("a b");
    (0..FORMS.len()).for_each(|k| src += &format!(" w{k}"));
    src += "\nprocedure main\n";
    for (k, (form, _)) in FORMS.iter().enumerate() {
        src += &format!("  ensures w{k} == ({form})\n");
    }
    src += "  skip\n";
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let clauses = &c.contracts[0].clauses;
    assert_eq!(clauses.len(), FORMS.len());
    let names = &c.program.vars;
    for a in CORNERS {
        for b in CORNERS {
            let mut words = vec![a, b];
            words.extend(FORMS.iter().map(|(_, f)| f(a, b)));
            let at = Words {
                names,
                words: &words,
                mem: &[],
                arrays: &[],
            };
            for (k, clause) in clauses.iter().enumerate() {
                assert_eq!(
                    clause.holds(&at, &at),
                    Some(true),
                    "{a:#x} {b:#x}: {}",
                    FORMS[k].0
                );
                let mut off = words.clone();
                off[k + 2] ^= 1;
                let off = Words { words: &off, ..at };
                assert_eq!(
                    clause.holds(&off, &off),
                    Some(false),
                    "{a:#x} {b:#x}: {}",
                    FORMS[k].0
                );
            }
        }
    }
}

#[test]
fn a_clause_reads_a_derived_form_as_its_core_operators() {
    let term = |cond: &str| {
        let src = format!("a b\nprocedure main\n  requires {cond}\n  skip\n");
        contracts::parse(&src).expect("parses").contracts[0].clauses[0]
            .term
            .clone()
    };
    assert_eq!(term("a != b"), term("!(a == b)"));
    assert_eq!(term("a >= b && b > 0"), term("!(a < b) & (0 < b)"));
    assert_eq!(term("a || b"), term("!!(a | b)"));
    assert_eq!(term("-a == b"), term("0 - a == b"));
}

#[test]
fn a_long_chain_of_logical_operators_is_refused_not_overflowed() {
    let chain = |n: usize| format!("y ^= x{}", " || s".repeat(n));
    parse_checked(&program(&chain(300))).expect("300 fit");
    let (code, m) = refused(&chain(400));
    assert_eq!(code, Code::TooDeep, "{m}");
    let src = format!(
        "a b\nprocedure main\n  requires a{}\n  skip\n",
        " && b".repeat(400)
    );
    let ds = contracts::parse(&src).expect_err("too deep");
    assert_eq!(ds[0].code, Code::TooDeep, "{ds:?}");
}

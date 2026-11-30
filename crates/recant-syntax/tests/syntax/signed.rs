//! The signed derived forms `<$`, `<=$`, `>$`, `>=$` and `>>$` (issue
//! #938): each reads to exactly the core operators spec/lang/README.md
//! (Expressions) states, in a statement and in a contract clause; the
//! lexer keeps `x<s` an unsigned compare; and on the two's-complement
//! corners and every shift count 0..=31 the forms give the i32 results,
//! through core.bend's own `eval` (the contract reading) and, opt-in, its
//! `exec` in Bend 2 forward and backward.

use crate::cases::example;
use recant_syntax::contracts::{self, Term, Words};
use recant_syntax::diag::Code;
use recant_syntax::runs::Outcome;
use recant_syntax::{lower::lower, parse, parse_checked, print::print};

/// The corner words: i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1 and
/// i32::MAX.
const CORNERS: [i32; 7] = [i32::MIN, i32::MIN + 1, -1, 0, 1, i32::MAX - 1, i32::MAX];

/// The program `x s y` whose `main` is `stmt`.
fn program(stmt: &str) -> String {
    format!("x s y\nprocedure main\n  {stmt}\n")
}

/// The span-free tree of [`program`]`(stmt)`.
fn tree(stmt: &str) -> recant_syntax::ast::Program {
    let src = program(stmt);
    parse_checked(&src)
        .unwrap_or_else(|d| panic!("{stmt}: {d:?}"))
        .unspanned()
}

/// The core term of `main` of [`program`]`(stmt)`.
fn core(stmt: &str) -> String {
    let p = parse(&program(stmt)).unwrap_or_else(|d| panic!("{stmt}: {d:?}"));
    lower(&p).unwrap_or_else(|d| panic!("{stmt}: {d:?}")).prog
}

#[test]
fn each_signed_form_reads_to_its_stated_core_operators() {
    let cases = [
        ("y ^= x <$ s", "y ^= (x ^ 0x80000000) < (s ^ 0x80000000)"),
        ("y ^= x >$ s", "y ^= (s ^ 0x80000000) < (x ^ 0x80000000)"),
        (
            "y ^= x <=$ s",
            "y ^= !((s ^ 0x80000000) < (x ^ 0x80000000))",
        ),
        (
            "y ^= x >=$ s",
            "y ^= !((x ^ 0x80000000) < (s ^ 0x80000000))",
        ),
        // a literal operand is biased when read
        ("y ^= x >$ 5", "y ^= 0x80000005 < (x ^ 0x80000000)"),
        ("y ^= 0xFFFFFFFF <$ x", "y ^= 0x7FFFFFFF < (x ^ 0x80000000)"),
        // operands bind as the other comparisons' do
        (
            "y ^= x + 1 <$ s & 3",
            "y ^= ((x + 1) ^ 0x80000000) < ((s & 3) ^ 0x80000000)",
        ),
        // >>$ chains to the left with << and >>
        (
            "y ^= x << 16 >>$ 16",
            "y ^= (((x << 16) ^ 0x80000000) >> 16) - 0x8000",
        ),
    ];
    for (form, written) in cases {
        assert_eq!(tree(form), tree(written), "{form}");
        assert_eq!(core(form), core(written), "{form}");
    }
    assert_eq!(
        core("y ^= x <$ s"),
        "SUpd{OXor{}, 2n, ELt{EXor{EVar{0n}, ELit{lit(2147483648)}}, \
         EXor{EVar{1n}, ELit{lit(2147483648)}}}}"
    );
}

#[test]
fn every_arithmetic_shift_count_reads_to_the_biased_logical_shift() {
    for k in 0..=40u32 {
        let j = k.min(31);
        let form = format!("y ^= x >>$ {k}");
        let written = format!("y ^= ((x ^ 0x80000000) >> {j}) - {}", 0x8000_0000u32 >> j);
        assert_eq!(tree(&form), tree(&written), "{form}");
    }
    // a `const` amount is its value
    let src = "const K = 9\nx s y\nprocedure main\n  y ^= x >>$ K\n";
    let with_const = parse_checked(src).expect("checks").unspanned();
    assert_eq!(with_const, tree("y ^= ((x ^ 0x80000000) >> 9) - 4194304"));
}

#[test]
fn printing_a_signed_form_gives_its_core_operators_back() {
    let p = parse_checked(&program("y ^= x <=$ s >>$ 3")).expect("checks");
    let text = print(&p);
    // the printer writes the core operators, which read to the same tree
    assert!(!text.contains('$'), "{text}");
    assert!(text.contains("2147483648"), "{text}");
    let again = parse_checked(&text).expect("the printed program checks");
    assert_eq!(again.unspanned(), p.unspanned(), "{text}");
}

#[test]
fn the_lexer_keeps_a_variable_after_less_an_unsigned_compare() {
    // no symbol ends in a letter: `x<s` is `x < s`, with the variable `s`
    assert_eq!(tree("y ^= x<s"), tree("y ^= x < s"));
    assert_eq!(
        core("y ^= x<s"),
        "SUpd{OXor{}, 2n, ELt{EVar{0n}, EVar{1n}}}"
    );
    assert_eq!(tree("y ^= x<$s"), tree("y ^= x <$ s"));
    assert_eq!(tree("y ^= x>$s"), tree("y ^= s <$ x"));
    assert_eq!(tree("y ^= x>>$3"), tree("y ^= x >>$ 3"));
    // `<s` is `<` then the variable `s`, so `x <s s` is two operands
    let ds = parse_checked(&program("y ^= x <s s")).expect_err("refused");
    assert_eq!(ds[0].code, Code::Syntax, "{ds:?}");
}

/// The single diagnostic of [`program`]`(stmt)`: its code and message.
fn refused(stmt: &str) -> (Code, String) {
    let ds = parse_checked(&program(stmt)).expect_err("refused");
    assert_eq!(ds.len(), 1, "{stmt}: {ds:?}");
    (ds[0].code, ds[0].message.clone())
}

#[test]
fn near_misses_of_the_signed_forms_are_refused() {
    // no unsigned `>`, `>=` or `<=`: a bare `>` starts no token
    for stmt in ["y ^= x >= s", "y ^= x > s"] {
        let (code, m) = refused(stmt);
        assert_eq!(code, Code::BadCharacter, "{stmt}: {m}");
        assert!(m.contains("'>'"), "{stmt}: {m}");
    }
    let (code, m) = refused("y ^= x <= s");
    assert_eq!(code, Code::Syntax, "{m}");
    // a signed comparison does not chain
    let (code, m) = refused("y ^= x <$ s <$ y");
    assert_eq!(code, Code::Syntax, "{m}");
    assert!(m.contains("found `<$`"), "{m}");
    // the amount of `>>$` is a constant, as for `>>`
    let (code, m) = refused("y ^= x >>$ s");
    assert_eq!(code, Code::InvalidConst, "{m}");
    assert!(m.contains("`s` is not a declared const"), "{m}");
    let (code, m) = refused("y ^= x >$= s");
    assert_eq!(code, Code::Syntax, "{m}");
    // an operand that mentions the updated word is refused as for `<`
    let ds = parse_checked(&program("y ^= y <$ x")).expect_err("refused");
    assert_eq!(ds[0].code, Code::SelfUpdate, "{ds:?}");
}

/// A program whose `main` writes every signed form of `a` and `b`: the
/// words a, b, lt, le, gt, ge, then s0..s31 = a >>$ 0..31.
fn kernel() -> String {
    let mut s = String::from("a b lt le gt ge");
    (0..32).for_each(|k| s += &format!(" s{k}"));
    s += "\nprocedure main\n  lt ^= a <$ b;\n  le ^= a <=$ b;\n  gt ^= a >$ b;\n  ge ^= a >=$ b";
    (0..32).for_each(|k| s += &format!(";\n  s{k} ^= a >>$ {k}"));
    s + "\n"
}

/// The i32 results of [`kernel`] from a and b.
fn model(a: i32, b: i32) -> Vec<u32> {
    let mut w = vec![
        a as u32,
        b as u32,
        u32::from(a < b),
        u32::from(a <= b),
        u32::from(a > b),
        u32::from(a >= b),
    ];
    w.extend((0..32).map(|k| (a >> k) as u32));
    w
}

/// The corner pairs, every one of each with each.
fn pairs() -> impl Iterator<Item = (i32, i32)> {
    CORNERS
        .iter()
        .flat_map(|&a| CORNERS.iter().map(move |&b| (a, b)))
}

/// The same forms as contract clauses `ensures w == form` hold on the i32
/// results (core.bend `eval` on their terms) and fail one bit off.
#[test]
fn signed_forms_in_clauses_evaluate_to_the_i32_results_on_every_corner() {
    let mut src = kernel();
    let mut clauses = String::from(
        "  ensures lt == (a <$ b)\n  ensures le == (a <=$ b)\n  \
         ensures gt == (a >$ b)\n  ensures ge == (a >=$ b)\n",
    );
    (0..32).for_each(|k| clauses += &format!("  ensures s{k} == a >>$ {k}\n"));
    src = src.replacen("procedure main\n", &format!("procedure main\n{clauses}"), 1);
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let clauses = &c.contracts[0].clauses;
    assert_eq!(clauses.len(), 36);
    let names = &c.program.vars;
    for (a, b) in pairs() {
        let start: Vec<u32> = [vec![a as u32, b as u32], vec![0; 36]].concat();
        let end = model(a, b);
        let entry = Words {
            names,
            words: &start,
            mem: &[],
            arrays: &[],
        };
        for (i, k) in clauses.iter().enumerate() {
            let holds = |words: &[u32]| {
                let exit = Words {
                    names,
                    words,
                    mem: &[],
                    arrays: &[],
                };
                k.holds(&entry, &exit)
            };
            assert_eq!(holds(&end), Some(true), "{a} {b}: clause {i}");
            let mut off = end.clone();
            off[i + 2] ^= 1 << (i % 32);
            assert_eq!(holds(&off), Some(false), "{a} {b}: clause {i} one bit off");
        }
    }
    // a clause's signed form is the term of its written core operators
    let term = |cond: &str| {
        let src = format!("procedure main\n  requires {cond}\n  skip\n");
        contracts::parse(&format!("a b\n{src}"))
            .expect("parses")
            .contracts[0]
            .clauses[0]
            .term
            .clone()
    };
    assert_eq!(
        term("a <=$ b"),
        term("!((b ^ 0x80000000) < (a ^ 0x80000000))")
    );
    assert_eq!(
        term("a >>$ 31 == 0"),
        term("((a ^ 0x80000000) >> 31) - 1 == 0")
    );
    assert!(matches!(term("a >$ 7"), Term::Bin(_, l, _) if *l == Term::Lit(0x8000_0007)));
}

/// The real pid_struct contract states its integrator bound with `>$`.
#[test]
fn pid_struct_states_its_integrator_bound_signed() {
    let src = example("scoped/pid_struct.rc");
    assert!(src.contains("ensures !(s.integ >$ INTEG_MAX)"));
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let bound = &c.contracts[0].clauses[4].term;
    let biased = Term::Lit(0x7FFF_0000 ^ 0x8000_0000);
    let Term::Not(lt) = bound else {
        panic!("{bound:?}")
    };
    assert!(
        matches!(&**lt, Term::Bin(_, l, _) if **l == biased),
        "{bound:?}"
    );
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn signed_forms_hold_on_core_bend_on_every_corner_forward_and_backward() {
    use recant_syntax::corebend::{Exec, exec_all};
    let t = lower(&parse(&kernel()).expect("parses")).expect("lowers");
    let all: Vec<(i32, i32)> = pairs().collect();
    let execs: Vec<Exec> = all
        .iter()
        .map(|&(a, b)| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse: false,
            and_back: true,
            fuel: 4,
            budget: 0,
            start: [vec![a as u32, b as u32], vec![0; 36]].concat(),
            vars: t.vars,
        })
        .collect();
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    let got = exec_all(&core, &execs, "recant-syntax-signed").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got.len(), all.len());
    for ((&(a, b), x), got) in all.iter().zip(&execs).zip(&got) {
        assert_eq!(got[0], Outcome::Ok(model(a, b)), "{a} {b}: forward");
        assert_eq!(got[1], Outcome::Ok(x.start.clone()), "{a} {b}: backward");
    }
}

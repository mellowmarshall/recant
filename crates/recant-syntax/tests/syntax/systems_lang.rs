//! The systems surface of issue #1054 beyond the operators: binary and
//! `_`-separated literals (and the bad literals `R-LEX-002` refuses),
//! compile-time `const` expressions folded with core.bend's word
//! semantics (and the forms `R-WF-017` refuses), the symmetric
//! `assert e`, and `from ... until` without its `loop` part.

use recant_syntax::contracts;

use recant_ast::contracts::Words;
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::parse;
use recant_syntax::parse_checked;
use recant_syntax::parse_file_checked;
use recant_syntax::print::print;

fn program(stmt: &str) -> String {
    format!("x s y\nprocedure main\n  {stmt}\n")
}

fn tree(src: &str) -> recant_ast::ast::Program {
    parse_checked(src)
        .unwrap_or_else(|d| panic!("{src}: {d:?}"))
        .unspanned()
}

/// The diagnostics of `src`: codes and messages.
fn refused(src: &str) -> Vec<(Code, String)> {
    let ds = parse_checked(src).expect_err("refused");
    ds.into_iter().map(|d| (d.code, d.message)).collect()
}

// ---------------------------------------------------------------- literals

#[test]
fn binary_and_separated_literals_read_to_their_words() {
    let cases: [(&str, u32); 10] = [
        ("0b1010_0101", 0xA5),
        ("0B1", 1),
        ("0b0", 0),
        ("1_000_000", 1_000_000),
        ("0xDEAD_BEEF", 0xDEAD_BEEF),
        ("0Xdead_beef", 0xDEAD_BEEF),
        ("4_294_967_295", u32::MAX),
        ("0b1111_1111_1111_1111_1111_1111_1111_1111", u32::MAX),
        ("0b1000_0000_0000_0000_0000_0000_0000_0000", 0x8000_0000),
        ("0x7FFF_FFFF", 0x7FFF_FFFF),
    ];
    for (lit, v) in cases {
        let with = tree(&program(&format!("y ^= {lit}")));
        assert_eq!(with, tree(&program(&format!("y ^= {v}"))), "{lit}");
    }
    // a separated literal is a `const`, a `for` bound, an array size and a
    // shift amount like any other number
    let src = "const K = 0b10\narray a[0b100]\nx y\nprocedure main\n  \
               for i = 0b0 to 1_0 do y ^= x << 0b1_1 rof;\n  y += K";
    parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
}

#[test]
fn bad_literals_are_refused_with_what_is_wrong() {
    let cases = [
        ("0b", "the prefix `0b` must be followed directly by a digit"),
        ("0B", "the prefix `0B` must be followed directly by a digit"),
        (
            "0b_",
            "the prefix `0b` must be followed directly by a digit",
        ),
        (
            "0x_",
            "the prefix `0x` must be followed directly by a digit",
        ),
        (
            "0x_1",
            "the prefix `0x` must be followed directly by a digit",
        ),
        (
            "0b_1",
            "the prefix `0b` must be followed directly by a digit",
        ),
        (
            "12_",
            "a digit separator `_` stands only between two digits",
        ),
        (
            "0xff_",
            "a digit separator `_` stands only between two digits",
        ),
        (
            "0b10_",
            "a digit separator `_` stands only between two digits",
        ),
        (
            "1__0",
            "a digit separator `_` stands only between two digits",
        ),
        (
            "0b1__0",
            "a digit separator `_` stands only between two digits",
        ),
        (
            "0xA__B",
            "a digit separator `_` stands only between two digits",
        ),
        ("0b102", "a binary literal has only the digits 0 and 1"),
        ("0b12", "a binary literal has only the digits 0 and 1"),
        ("12ab", "a number runs into `ab`"),
        ("0xfg", "a number runs into `g`"),
        ("18_446_744_073_709_551_616", "must be below 2^64"),
        ("0x1_0000_0000_0000_0000", "must be below 2^64"),
        (
            "0b1_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000",
            "must be below 2^64",
        ),
    ];
    for (lit, says) in cases {
        let ds = refused(&program(&format!("y ^= {lit}")));
        assert_eq!(ds.len(), 1, "{lit}: {ds:?}");
        assert_eq!(ds[0].0, Code::BadLiteral, "{lit}: {ds:?}");
        assert!(ds[0].1.contains(&format!("`{lit}`")), "{lit}: {}", ds[0].1);
        assert!(ds[0].1.contains(says), "{lit}: {}", ds[0].1);
    }
}

// ---------------------------------------------------------------- const

/// The word `const C = e` folds to.
fn folded(e: &str) -> u32 {
    let src = format!("const C = {e}\ny\nprocedure main\n  y ^= C\n");
    let p = parse_checked(&src).unwrap_or_else(|d| panic!("{e}: {d:?}"));
    let t = lower(&p).unwrap_or_else(|d| panic!("{e}: {d:?}"));
    let lit = t
        .prog
        .split("lit(")
        .nth(1)
        .and_then(|r| r.split(')').next());
    lit.and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("{e}: {}", t.prog))
}

#[test]
fn const_expressions_fold_with_core_word_semantics() {
    let cases: [(&str, u32); 22] = [
        ("(1 << 8) - 1", 255),
        ("-1", u32::MAX),
        ("~0", u32::MAX),
        ("!5", 0),
        ("!0", 1),
        ("3 > 2 && 1 || 0", 1),
        ("0x8000_0000 >>$ 31", u32::MAX),
        ("0x8000_0000 >>$ 40", u32::MAX),
        ("0x8000_0000 >> 31", 1),
        ("1 << 32", 0),
        ("1 << 31", 0x8000_0000),
        ("-0x8000_0000 <$ 0", 1),
        ("0xFFFF_FFFF <$ 0", 1),
        ("0xFFFF_FFFF < 0", 0),
        ("0xFFFF_FFFF + 2", 1),
        ("0 - 1", u32::MAX),
        ("0x1_0001 * 0x1_0001", 0x0002_0001),
        ("0b1100 ^ 0b1010 | 0b1_0000 & 0b1_1111", 0b1_0110),
        ("5 != 5 || 4 >= 4", 1),
        ("2 <= 1 && 1", 0),
        ("0x7FFF_FFFF >=$ 0x8000_0000", 1),
        ("(32 - 3 - 5 - 8) << 1 >> 1", 16),
    ];
    for (e, v) in cases {
        assert_eq!(folded(e), v, "{e}");
    }
    // later consts read earlier ones, and their shift amounts too
    let src = "const KB = 1 << 10\nconst MB = KB * KB\nconst SH = 3\nconst M = (MB >> SH) - 1\n\
               y\nprocedure main\n  y ^= M";
    assert_eq!(tree(src), tree("y\nprocedure main\n  y ^= 131071"));
}

/// Every operator on the corner words: the folded `const` equals the
/// clause term of the same expression (core.bend `eval` on its core
/// operators): the folder and the reader of a derived form agree.
#[test]
fn the_const_folder_agrees_with_the_core_operators_on_every_corner() {
    const CORNERS: [u32; 5] = [0, 1, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];
    let ops = [
        "+", "-", "*", "&", "^", "|", "==", "!=", "<", "<=", ">", ">=", "<$", "<=$", ">$", ">=$",
        "&&", "||",
    ];
    let mut src = String::new();
    let mut exprs = Vec::new();
    for a in CORNERS {
        for b in CORNERS {
            for op in ops {
                exprs.push(format!("({a:#x}) {op} ({b:#x})"));
            }
            exprs.push(format!("-({a:#x}) >>$ {}", b % 33));
            exprs.push(format!("!{a:#x} || ~{b:#x} << {}", a % 33));
        }
    }
    for (k, e) in exprs.iter().enumerate() {
        src += &format!("const C{k} = {e}\n");
    }
    src += "y\nprocedure main\n";
    for (k, e) in exprs.iter().enumerate() {
        src += &format!("  requires C{k} == ({e})\n");
    }
    src += "  skip\n";
    let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{d:?}"));
    let words = Words {
        names: &c.program.vars,
        words: &[0],
        mem: &[],
        arrays: &[],
    };
    for (k, clause) in c.contracts[0].clauses.iter().enumerate() {
        assert_eq!(clause.holds(&words, &words), Some(true), "{}", exprs[k]);
    }
}

#[test]
fn a_const_expression_reads_only_constants() {
    let cases = [
        ("x\nconst A = x + 1", "`x` is not a declared const"),
        (
            "const A = B + 1\nconst B = 1",
            "`B` is not a declared const",
        ),
        ("const A = 1 << x\nx", "`x` is not a declared const"),
        (
            "struct T { f }\nstruct T s\nconst A = s.f",
            "`s.f` is a struct field, not a constant",
        ),
        (
            "const A = old(x)\nx",
            "`old` reads an entry state, not a constant",
        ),
        (
            "const A = m[0]",
            "`m[e]` reads the data memory, not a constant",
        ),
        (
            "array a[2]\nconst A = a[0]",
            "`a[e]` reads an array element, not a constant",
        ),
    ];
    for (decls, says) in cases {
        let src = format!("{decls}\ny\nprocedure main\n  y ^= 1\n");
        let ds = refused(&src);
        assert_eq!(ds.len(), 1, "{decls}: {ds:?}");
        assert_eq!(ds[0].0, Code::InvalidConst, "{decls}: {ds:?}");
        assert!(ds[0].1.contains(says), "{decls}: {}", ds[0].1);
    }
    // a const whose expression failed is not diagnosed again where used
    let src = "const A = x + 1\nconst B = A * 2\nx y\nprocedure main\n  y ^= B";
    assert_eq!(refused(src).len(), 1);
}

#[test]
fn a_const_expression_works_everywhere_a_const_word_does() {
    let src = "const N = 2 * 2\nconst LAST = N - 1\nconst SH = N + N\narray a[N]\nx y t\n\
               procedure main\n  requires x <= LAST && y == -1\n  \
               for i = 0 to LAST do t ^= x << SH rof";
    let p = parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
    let text = print(&p);
    assert!(text.contains("x << 8"), "{text}");
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let term = &c.contracts[0].clauses[0].term;
    assert_eq!(
        *term,
        contracts::parse("x y t\nprocedure main\n  requires !(3 < x) & (y == 4294967295)\n  skip")
            .expect("parses")
            .contracts[0]
            .clauses[0]
            .term
    );
}

#[test]
fn an_imported_const_expression_is_folded_for_the_importer() {
    let dir = std::env::temp_dir().join(format!("recant-1054-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let lib = "const BITS = 0b101\nconst MASK = (1 << BITS) - 1\n";
    std::fs::write(dir.join("masks.rc"), lib).expect("write");
    let root = dir.join("root.rc");
    let src = "import \"masks.rc\"\nconst TOP = MASK << 1 | 1\nx y\nprocedure main\n  y ^= x & TOP";
    std::fs::write(&root, src).expect("write");
    let p = parse_file_checked(&root, src).unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(p.unspanned(), tree("x y\nprocedure main\n  y ^= x & 63"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- if

#[test]
fn derived_operators_in_an_if_condition_and_an_omitted_fi() {
    // the omitted `fi` reuses the condition, its derived form included
    assert_eq!(
        tree(&program("if x != 0 && s >= 2 then y += 1 fi")),
        tree(&program(
            "if !(x == 0) & !(s < 2) then y += 1 else skip fi !(x == 0) & !(s < 2)"
        ))
    );
    // a branch that writes a word the derived condition reads is still
    // R-WF-026
    let ds = refused(&program("if x > 0 || s != 1 then s += 1 fi"));
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].0, Code::IfConditionWrite, "{ds:?}");
    // an explicit `fi` may use any derived form
    parse_checked(&program("if x <= 3 then y += x else y -= -x fi y >= x"))
        .unwrap_or_else(|d| panic!("{d:?}"));
}

// ---------------------------------------------------------------- assert

#[test]
fn assert_reads_to_the_symmetric_if() {
    assert_eq!(
        tree(&program("assert x != 0")),
        tree(&program("if 1 then skip else skip fi !(x == 0)"))
    );
    let p = parse_checked(&program("y += x;\n  assert y >= x")).expect("checks");
    let core = lower(&p).expect("lowers").prog;
    assert!(
        core.ends_with("SIf{ELit{lit(1)}, SSkip{}, SSkip{}, ENot{ELt{EVar{2n}, EVar{0n}}}}}"),
        "{core}"
    );
    // it writes nothing, so it leaves an omitted `fi` assertion valid
    parse_checked(&program(
        "if x == 1 then\n    assert y != 0;\n    s += y\n  fi",
    ))
    .unwrap_or_else(|d| panic!("{d:?}"));
    // and it is a statement anywhere a statement is
    parse_checked(&program("from x == 0 do assert s < 9; x += 1 until x == 3"))
        .unwrap_or_else(|d| panic!("{d:?}"));
}

#[test]
fn assert_refuses_what_a_statement_expression_refuses() {
    let one = |stmt: &str| {
        let ds = refused(&program(stmt));
        assert_eq!(ds.len(), 1, "{stmt}: {ds:?}");
        ds[0].0
    };
    assert_eq!(one("assert old(x) == x"), Code::MisplacedOld);
    assert_eq!(one("assert m[0] == x"), Code::MemoryRead);
    assert_eq!(one("assert z == 0"), Code::Undeclared);
    assert_eq!(one("assert"), Code::Syntax);
    // `assert` is a keyword now: no variable may be named so
    let ds = refused("assert\nprocedure main\n  skip");
    assert_eq!(ds[0].0, Code::Syntax, "{ds:?}");
}

// ---------------------------------------------------------------- loop

#[test]
fn a_loop_without_its_loop_part_is_loop_skip() {
    let without = "x n\nprocedure main\n  from x == 0 do x += 1 until x == n";
    let with = "x n\nprocedure main\n  from x == 0 do x += 1 loop skip until x == n";
    assert_eq!(tree(without), tree(with));
    let p = parse(without).expect("parses");
    assert!(
        print(&p).contains("loop"),
        "printed with its core `loop skip`"
    );
    // a `loop` keyword with no statements after it is still an error
    let ds = refused("x n\nprocedure main\n  from x == 0 do x += 1 loop until x == n");
    assert_eq!(ds[0].0, Code::Syntax, "{ds:?}");
}

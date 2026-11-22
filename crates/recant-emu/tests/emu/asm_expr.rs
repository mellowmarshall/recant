//! Assembler expressions (finding 7 of #90): `expr := term (("+" | "-")
//! term)*`, `term := ("+" | "-")* atom`, `atom := number | label`, with
//! unary signs on any term.

use recant_emu::asm::assemble;
use recant_emu::asm_operand::{Labels, eval};

fn labels() -> Labels {
    [("top".to_string(), 10u32), ("x.1".to_string(), 3)]
        .into_iter()
        .collect()
}

#[test]
fn signed_and_unary_terms() {
    let l = labels();
    for (src, want) in [
        ("4", 4),
        ("+4", 4),
        ("-4", -4),
        ("- -4", 4),
        ("--4", 4),
        ("+-4", -4),
        ("-0x10", -16),
        ("0b1_01", 5),
        ("top", 10),
        ("-top", -10),
        ("+top", 10),
        ("top + -4", 6),
        ("top+-4", 6),
        ("top - -4", 14),
        ("top - 4", 6),
        ("top + + 4", 14),
        ("-top + x.1", -7),
        ("top - x.1 - 1", 6),
        ("  - top - - x.1  ", -7),
    ] {
        assert_eq!(eval(src, &l), Ok(want), "`{src}`");
    }
}

#[test]
fn malformed_expressions_are_errors() {
    let l = labels();
    for (src, msg) in [
        ("", "missing operand"),
        ("+", "missing number or label"),
        ("-", "missing number or label"),
        ("top +", "missing number or label"),
        ("top - -", "missing number or label"),
        ("4 4", "bad number or label `4 4`"),
        ("nowhere + 1", "unknown label `nowhere`"),
        ("0x", "bad number or label `0x`"),
        ("0x7fffffffffffffff + 1", "overflows"),
    ] {
        let e = eval(src, &l).expect_err(src);
        assert!(e.contains(msg), "`{src}`: {e}");
    }
}

/// The grammar through the assembler: immediates, a raw branch offset and
/// a directive value.
#[test]
fn assembler_accepts_signed_terms() {
    let p = assemble(
        "top: ADDI r1, end + -1\n\
         ADDI r2, -top - -2\n\
         BNZ r3, end - top + -2\n\
         .reg r4, +7\n\
         end: HALT\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let w = &p.machine.prog;
    assert_eq!(w[0] & 0xffff, 2); // end = 3: 3 - 1
    assert_eq!(w[1] & 0xffff, 2); // -0 + 2
    assert_eq!(w[2] & 0xffff, 1); // 3 - 0 - 2
    assert_eq!(p.machine.regs[4], 7);
}

/// In an offset field a lone label is relative, so a sign before a lone
/// label (which would be absolute) is rejected; other expressions stay raw.
#[test]
fn signed_lone_label_offsets_are_rejected() {
    for src in [
        "top: BRA +top\nHALT",
        "top: BRA -top\nHALT",
        "top: BNZ r1, + top\nHALT",
        "top: CBNZ r1, - - top\nHALT",
    ] {
        let e = assemble(src).expect_err(src);
        assert!(
            e.msg.contains("a sign before a lone label is not allowed"),
            "{src}: {e}"
        );
    }
    let p = assemble("HALT\ntop: BRA 0 - top\nBNZ r1, top\nCBNZ r1, top + 1\nHALT")
        .unwrap_or_else(|e| panic!("{e}"));
    let w = &p.machine.prog;
    assert_eq!(w[1] & 0x03ff_ffff, 0x03ff_ffff); // raw -1
    assert_eq!(w[2] & 0xffff, 0xffff); // relative: 1 - 2
    assert_eq!(w[3] & 0xffff, 2); // raw 1 + 1
}

/// A `.word` counts one word in either case (`.word`, `.WORD`), so a label
/// after it is at the index past it (#254 review: the one-pass line scan's
/// case test had no case in the tests).
#[test]
fn a_word_directive_counts_in_either_case() {
    for word in [".word", ".WORD", ".Word"] {
        let src = format!("    HALT\n    {word} 7\nafter:\n    HALT\n");
        let (l, n) = recant_emu::asm::extent(&src).expect("reads");
        assert_eq!(l.get("after"), Some(&2), "{word}");
        assert_eq!(n, 3, "{word}");
        assert_eq!(
            recant_emu::asm::labels(&src).expect("reads").get("after"),
            Some(&2),
            "{word}"
        );
    }
}

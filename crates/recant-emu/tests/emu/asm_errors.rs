//! Assembler range errors: branch and come-from offsets must fit their
//! signed fields (off16: -32768..=32767; off26: -2^25..=2^25-1).

use recant_emu::asm::assemble;

/// A branch at 0 to a label `n` words ahead, over `n - 1` filler words; the
/// target is the come-from that pairs with it.
fn jump_over(n: usize) -> String {
    let mut s = String::from(".reg r1, 1\nfrom: BNZ r1, to\n");
    s.push_str(&"    ADDI r2, 1\n".repeat(n - 1));
    s.push_str("to: CBNZ r1, from\n    HALT\n");
    s
}

#[test]
fn label_offsets_must_fit_off16() {
    let ok = assemble(&jump_over(32767)).expect("+32767 fits");
    assert_eq!(ok.machine.prog[0] & 0xffff, 0x7fff);
    let e = assemble(&jump_over(32768)).expect_err("+32768 does not fit");
    assert_eq!(e.line, 2, "{e}");
    assert!(e.msg.contains("offset 32768 is out of range"), "{e}");
}

#[test]
fn backward_label_offsets_must_fit_off16() {
    // A come-from at the top whose branch is 32768 (then 32769) words below.
    for (n, fits) in [(32768usize, true), (32769, false)] {
        let mut s = String::from("to: CBGTZ r1, from\n");
        s.push_str(&"    ADDI r2, 1\n".repeat(n - 1));
        s.push_str("from: BGTZ r1, to\n    HALT\n");
        match assemble(&s) {
            Ok(p) if fits => assert_eq!(p.machine.prog[n] & 0xffff, 0x8000),
            Err(e) if !fits => assert!(e.msg.contains("out of range"), "{e}"),
            r => panic!("{n}: {r:?}"),
        }
    }
}

#[test]
fn raw_offsets_must_fit_their_signed_fields() {
    for (src, fits) in [
        ("BNZ r1, 32767", true),
        ("BNZ r1, -32768", true),
        ("BNZ r1, 32768", false),
        ("CBNZ r1, 65535", false),
        ("BNZ r1, -32769", false),
        ("BRA 33554431", true),
        ("BRA -33554432", true),
        ("CBRA 33554432", false),
        ("BRA 67108863", false),
        ("BRA -33554433", false),
    ] {
        assert_eq!(assemble(src).is_ok(), fits, "{src}");
    }
    // Immediates keep both spellings: XORI is zero-extended.
    assert!(assemble("XORI r1, 65535").is_ok());
    assert!(assemble("ADDI r1, -32768").is_ok());
}

/// A mnemonic or a register, in any case, is not a label; the mnemonics
/// are upper case, which the label check's lookup (`asm::strip_labels`)
/// relies on.
#[test]
fn mnemonics_and_registers_are_not_labels() {
    use recant_emu::isa::MNEMONICS;
    for m in MNEMONICS {
        assert_eq!(m, m.to_ascii_uppercase(), "{m}");
        for name in [m.to_string(), m.to_ascii_lowercase()] {
            let e = assemble(&format!("{name}: HALT\n")).expect_err(&name);
            assert!(e.msg.contains("cannot be a label"), "{name}: {e:?}");
        }
    }
    for name in ["r0", "R31"] {
        let e = assemble(&format!("{name}: HALT\n")).expect_err(name);
        assert!(e.msg.contains("cannot be a label"), "{name}: {e:?}");
    }
    assert!(assemble("r32: HALT\n").is_ok());
    assert!(assemble("halted: HALT\n").is_ok());
}

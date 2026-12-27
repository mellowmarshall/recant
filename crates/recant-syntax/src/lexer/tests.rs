use std::path::PathBuf;

use super::fallback::lex_reference;
use super::lex;
use super::tables::tables;
use crate::grammar::TERMINALS;

fn assert_parity(src: &str) {
    let fast = lex(src);
    let reference = lex_reference(src);
    assert_eq!(fast.tokens, reference.tokens, "tokens mismatch for {src:?}");
    assert_eq!(fast.errors, reference.errors, "errors mismatch for {src:?}");
    assert_eq!(fast.end, reference.end, "end mismatch for {src:?}");
}

#[test]
fn tables_derive_from_grammar_and_enable_fast_paths() {
    let t = tables();
    assert!(t.fast_lex);
    assert!(t.fast_quoted);
    for text in TERMINALS {
        let lead = usize::from(text.as_bytes()[0]);
        assert!(
            t.by_byte[lead].iter().any(|entry| entry.text == text),
            "missing terminal {text:?} from lead-byte dispatch table"
        );
    }
    for bucket in &t.by_byte {
        for pair in bucket.windows(2) {
            assert!(pair[0].text.len() >= pair[1].text.len());
        }
    }
}

#[test]
fn fast_lexer_matches_reference_on_representative_inputs() {
    let comment_prefix = std::str::from_utf8(tables().comment_prefix).unwrap();
    let comment_cases = [
        format!("{comment_prefix} trailing without newline"),
        format!("{comment_prefix} \u{00e9} and \u{5b57}\r\n{comment_prefix} second\r"),
        format!("x0 += 1 {comment_prefix} inline\r\nx1 -= 2"),
    ];
    for case in &comment_cases {
        assert_parity(case);
    }

    let cases = [
        "edition \"2028\"\nregion Stage at 2lal {} channel ch: Stream<u32, 2> from Stage to B via wire",
        "edition \"2027\"\nregion channel Stream via send recv commit at 2lal",
        "",
        " \t\r\n ",
        "x0 x1\nprocedure main\n  x0 += x1; x0 -= 1; x0 ^= 2; x0 rotl= 3; x0 rotr= 4; x0 <=> x1\n",
        "procedure main\n  if x0 == 0 || x0 != 1 && x0 <$ 2 && x0 <=$ 3 && x0 >$ 4 && x0 >=$ 5 then skip fi x0 <= 6 && x0 >= 7 && (x0 >>$ 1) == (x0 << 2 >> 1) && (x0 /$ 3) == (x0 %$ 5)\n",
        "edition \"2027\"\nfn main(mut a: u32) {\n  let mut b = a *^ 2 + a *^$ 3;\n  for i in (0..=4).step_by(2).rev() {\n    b *= 2; b /= 2; b %= 3; b &= 7; b |= 1; b <<= 1; b >>= 1;\n    cant helper(&mut b); recant helper(&mut b);\n    a.skip; a..skip;\n  }\n  return b;\n}\nimpl Foo { fn bar(&mut self) { while 1 { break; continue; } retag x: A::B -> A::C } }\n",
        "edition \"2026\"\nfn cant recant in type impl self rev step_by return while break continue retag\nprocedure main\n  fn += cant; recant += in; a.skip; ..= += 1\n",
        "iffy rotl rotl= rotl== rotr= rotr_1 m main in_exch in_x edition len mut as\n",
        "0 1_000_000 4294967295 4294967296 18446744073709551615 0xDEAD_BEEF 0X0 0b1010_0101 0B1\n",
        "18446744073709551616 0X10F0F0F0F0F0F0F0F 0x 0X 0b 0B 0x_1 0b_1 0xfg 0b102 0b1_2 12_ 1__0 16a 0x1__2 12\u{00e9}\n",
        "\"\" \"hello\" \"h\u{00e9}llo \u{5b57}\" \"unterminated\n\"\\;\n",
        "'a' '\\n' '\\r' '\\t' '\\0' '\\\\' '\\'' '\\x41' b\"\" b\"hi\\n\\r\\t\\0\\\\\\\"\\x7f\" b\"a\t\"\n",
        "'' 'ab' '\\\"' '\u{00e9}' '\\x1g' '\\' b\"\\'\" b\"\\x0\" b\"abc\n\" b\"\u{00e9}\" 'a'b\n",
        "@ $ ` \u{00e9} \u{00e9}\u{5b57} \u{00e9}.skip x0 @#; \"\\; x1 @'a' @' foo\u{00e9}\n",
        "edition \"2027\"\n\u{00e9}.skip ..skip .skip\n",
    ];
    for case in cases {
        assert_parity(case);
    }
}

#[test]
fn fast_lexer_matches_reference_on_spec_examples() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut files = Vec::new();
    for dir in [base.clone(), base.join("memory")] {
        for entry in std::fs::read_dir(&dir).expect("examples directory is readable") {
            let path = entry.expect("directory entry").path();
            if path.extension().is_some_and(|ext| ext == "rc") {
                files.push(path);
            }
        }
    }
    files.push(base.join("scoped/bits.rc"));
    files.push(base.join("scoped/fixed.rc"));
    files.sort();
    assert!(!files.is_empty());
    for path in files {
        let src = std::fs::read_to_string(&path).expect("example is readable");
        assert_parity(&src);
    }
}

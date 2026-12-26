use crate::cli_fixture::DIRTY;
use recant_fmt::{TextEdit, apply_edits, format_edits, format_str};

#[track_caller]
fn round_trip(old: &str, new: &str) {
    let edits = format_edits(old, new);
    assert_eq!(edits, format_edits(old, new));
    assert_eq!(edits.is_empty(), old == new);
    let mut cursor = 0;
    for edit in &edits {
        assert!(cursor <= edit.start_byte);
        let span = &old[edit.start_byte..edit.end_byte];
        assert_ne!(span, edit.text);
        assert!(edit.start_line >= 1 && edit.start_line <= edit.end_line);
        if !span.is_empty() && !edit.text.is_empty() {
            assert_ne!(span.chars().next(), edit.text.chars().next());
            assert_ne!(span.chars().next_back(), edit.text.chars().next_back());
        }
        cursor = edit.end_byte;
    }
    assert_eq!(apply_edits(old, &edits).unwrap(), new);
}

#[test]
fn reconstructs_programs_and_line_ending_changes() {
    let program = concat!(
        "edition \"2027\"\n",
        "enum Mode{On,Off}\n",
        "struct Pair{x:u32,y:u32}\n",
        "const N:u32=3\n",
        "out:u32\n",
        "fn bump(){out+=N}\n",
        "fn main(){cant bump()}"
    );
    for source in [
        program,
        DIRTY,
        &program.replace('\n', "\r\n"),
        "x\nprocedure main\n skip",
    ] {
        let formatted = format_str(source).unwrap();
        round_trip(source, &formatted);
        round_trip(&formatted, source);
        round_trip(&formatted, &formatted);
    }
}

#[test]
fn arbitrary_utf8_edits_are_sorted_minimal_and_reversible() {
    let samples = [
        "",
        " ",
        "\n",
        "\r\n",
        "é",
        "ë",
        "🦀",
        "λ\r\n\r\n文",
        "λ\n文\n",
        "a\nb\n",
        "b\na",
        "a\n\n\nb\n",
        "a\n \nb\n",
        "x\ry\r",
        "x\ny\n",
        "x\n y",
        "\t\r\n\t",
    ];
    for old in samples {
        for new in samples {
            round_trip(old, new);
        }
    }
    round_trip(&"x\n".repeat(600), &"y\n".repeat(600));
}

fn edit(start_byte: usize, end_byte: usize, line: usize, text: &str) -> TextEdit {
    TextEdit {
        start_byte,
        end_byte,
        start_line: line,
        end_line: line,
        text: text.into(),
    }
}

#[test]
fn byte_spans_trim_shared_unicode_and_keep_original_line_numbers() {
    let old = "éλ\r\nunchanged\n🦀abc";
    let new = "éμ\r\nunchanged\n🦀aθc";
    let at = old.find('b').unwrap();
    assert_eq!(
        format_edits(old, new),
        [edit(2, 4, 1, "μ"), edit(at, at + 1, 3, "θ")]
    );
    assert_eq!(
        format_edits("α\r\nβ", "α\nβ\n"),
        [edit(2, 3, 1, ""), edit(6, 6, 2, "\n")]
    );
    assert_eq!(format_edits("a\nb\nc\n", "a\nc\n"), [edit(2, 4, 2, "")]);
    assert_eq!(format_edits("", "🦀\n"), [edit(0, 0, 1, "🦀\n")]);
}

#[test]
fn invalid_byte_spans_are_errors() {
    let source = "éabc";
    for invalid in [
        vec![edit(1, 2, 1, "")],
        vec![edit(0, 1, 1, "")],
        vec![edit(2, 0, 1, "")],
        vec![edit(5, usize::MAX, 1, "")],
        vec![edit(0, 3, 1, ""), edit(2, 4, 1, "")],
        vec![edit(4, 4, 1, "a"), edit(0, 2, 1, "")],
    ] {
        assert!(apply_edits(source, &invalid).is_err(), "{invalid:?}");
    }
}

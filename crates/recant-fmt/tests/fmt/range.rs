use crate::cli_fixture::{BROKEN, DIRTY, Temp, piped, run, status, stdin, text};
use recant_fmt::{format_lines, format_str, unified_diff};

const SOURCE: &str =
    "edition \"2027\"\r\nx:u32\r\ny:u32\r\nfn main(){\r\nx+=1\r\ny+=2\r\nx+=3\r\n}";
const PARTIAL: &str =
    "edition \"2027\"\r\nx:u32\r\ny:u32\r\nfn main(){\r\n  x += 1\n  y += 2\nx+=3\r\n}";

#[test]
fn range_preserves_neighbors_and_is_idempotent() {
    let once = format_lines(SOURCE, 5, 6).unwrap();
    assert_eq!(once, PARTIAL);
    assert_eq!(format_lines(&once, 5, 6).unwrap(), once);
    assert_eq!(format_lines(SOURCE, 9, usize::MAX).unwrap(), SOURCE);
    let unicode = "import \"λ🦀.rc\"\nx\nprocedure main\nx+=1;\nx+=2";
    let expected = unicode.replace("x+=1;", "  x += 1;");
    assert_eq!(format_lines(unicode, 4, 4).unwrap(), expected);
    assert_eq!(format_lines(&expected, 4, 4).unwrap(), expected);
    assert_eq!(format_lines(SOURCE, 8, 8).unwrap(), format!("{SOURCE}\n"));
}

#[test]
fn removing_a_blank_line_keeps_the_next_lines_indentation() {
    for eol in ["\n", "\r\n"] {
        let source = "edition \"2027\"\n\nfn main() {\n  skip\n\n\n  skip\n}\n".replace('\n', eol);
        let expected = source.replace(&eol.repeat(3), &eol.repeat(2));
        assert_eq!(format_lines(&source, 6, 6).unwrap(), expected);
        assert_eq!(
            format_lines(&source, 1, 8).unwrap(),
            format_str(&source).unwrap()
        );
    }
}

#[test]
fn full_range_matches_format_str_and_checks_all_syntax() {
    for source in [
        DIRTY,
        SOURCE,
        "x\nprocedure main\n  skip\n\n\n",
        "edition \"2027\"\nfn main(){skip}",
    ] {
        assert_eq!(
            format_lines(source, 1, source.lines().count()).unwrap(),
            format_str(source).unwrap()
        );
    }
    for (start, end) in [(0, 0), (0, 1), (3, 2)] {
        assert!(!format_lines(DIRTY, start, end).unwrap_err().is_empty());
    }
    assert_eq!(format_lines(BROKEN, 1, 1), format_str(BROKEN));
}

#[test]
fn expansion_and_duplicate_statements_stay_on_their_original_lines() {
    let source = "edition \"2027\"\n\nfn main(){skip\n  skip\nskip}\n";
    let expected = "edition \"2027\"\n\nfn main() {\n  skip\n  skip\nskip}\n";
    assert_eq!(format_lines(source, 3, 3).unwrap(), expected);
    assert_eq!(format_lines(source, 4, 4).unwrap(), source);
    assert_eq!(
        format_lines(source, 5, 5).unwrap(),
        source.replace("skip}", "  skip\n}")
    );
    let join = "edition \"2027\"\n\nfn main()\n{\n  skip\n}\n";
    assert_eq!(format_lines(join, 3, 3).unwrap(), join);
    assert_eq!(format_lines(join, 3, 4).unwrap(), format_str(join).unwrap());
}

#[test]
fn lines_cli_uses_the_same_partial_result_in_each_mode() {
    let temp = Temp::new();
    temp.put("a.rc", SOURCE);
    for args in [
        &["--lines=5:6", "-"][..],
        &["--lines", "5:6", "--stdout", "-"],
        &["--stdout", "--lines=5:6", "a.rc"],
    ] {
        let out = piped(&temp, args, SOURCE);
        status(&out, 0);
        assert_eq!(text(&out.stdout), PARTIAL);
        assert!(out.stderr.is_empty());
    }
    let check = stdin(&["--check", "--lines=5:6", "-"], SOURCE);
    status(&check, 1);
    assert_eq!(text(&check.stderr), "-\n");
    let diff = run(&temp, &["--lines", "5:6", "--diff", "a.rc"]);
    status(&diff, 1);
    assert_eq!(text(&diff.stdout), unified_diff("a.rc", SOURCE, PARTIAL));
    assert_eq!(temp.read("a.rc"), SOURCE);
    let write = run(&temp, &["--lines=5:6", "a.rc"]);
    status(&write, 0);
    assert_eq!(temp.read("a.rc"), PARTIAL);
    status(&run(&temp, &["--check", "--lines=5:6", "a.rc"]), 0);
    status(&stdin(&["--lines=1:1", "-"], BROKEN), 2);
}

#[test]
fn invalid_ranges_and_ambiguous_targets_are_rejected_before_writing() {
    let temp = Temp::new();
    temp.put("one/a.rc", DIRTY);
    temp.put("b.rc", DIRTY);
    for args in [
        &["--lines"][..],
        &["--lines=", "-"],
        &["--lines", "0:2", "-"],
        &["--lines=3:2", "-"],
        &["--lines=1", "-"],
        &["--lines=1:", "-"],
        &["--lines=a:b", "-"],
        &["--lines=1:2:3", "-"],
        &["--lines=1:2", "--lines", "1:2", "-"],
        &["--lines=1:2"],
        &["--lines=1:2", "one"],
        &["--lines=1:2", "b.rc", "one/a.rc"],
        &["--lines=1:2", "b.rc", "-"],
    ] {
        let out = piped(&temp, args, DIRTY);
        status(&out, 2);
        assert!(out.stdout.is_empty());
        assert!(
            text(&out.stderr)
                .lines()
                .next()
                .unwrap()
                .contains("--lines")
        );
    }
    assert_eq!(temp.read("one/a.rc"), DIRTY);
    assert_eq!(temp.read("b.rc"), DIRTY);
}

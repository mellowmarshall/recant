//! `// run:` lines are read strictly (#985): a list with no `]` or a `]`
//! with no `[`, and any text after the result that is not `with fuel N`,
//! `with budget N` or `with horizon`, is refused with an error that names
//! the fault, not taken as a different run.

use recant_syntax::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, Outcome, Run, outcome, runs, store};

/// The error of the one run line `line`, which must contain each of `says`.
fn refused(line: &str, says: &[&str]) {
    let e = runs(&format!("// run: {line}\n")).expect_err(line);
    for s in says {
        assert!(e.contains(s), "{line:?}: {e:?} does not say {s:?}");
    }
}

/// The one run of `line`.
fn read(line: &str) -> Run {
    let mut rs = runs(&format!("// run: {line}\n")).expect(line);
    assert_eq!(rs.len(), 1, "{line:?}");
    rs.remove(0)
}

#[test]
fn every_written_form_still_reads() {
    let r = read("[1, 2] -> [1, 2]");
    assert_eq!((r.start, r.want), (vec![1, 2], Outcome::Ok(vec![1, 2])));
    assert_eq!(
        (r.fuel, r.budget, r.horizon),
        (DEFAULT_FUEL, DEFAULT_BUDGET, false)
    );
    let r = read("[0x10, 0XfF] m [3] -> [16, 255] m [3, 4] with fuel 9 with budget 64");
    assert_eq!(r.start, vec![16, 255, 3]);
    assert_eq!(r.want, Outcome::Ok(vec![16, 255, 3, 4]));
    assert_eq!((r.fuel, r.budget), (9, 64));
    let r = read("[2, 1, 0] -> stop SFuel with budget 8 with fuel 2");
    assert_eq!(r.want, Outcome::Stop("SFuel".into()));
    assert_eq!((r.fuel, r.budget), (2, 8));
    assert!(read("[3, 0] -> [0, 3] with horizon").horizon);
    assert_eq!(read("[] -> []").start, Vec::<u32>::new());
}

#[test]
fn an_unclosed_bracket_is_refused_in_each_list() {
    refused("[1, 2 -> [1, 2]", &["store", "unclosed `[`"]);
    refused("[1, 2] -> [1, 2", &["store", "unclosed `[`"]);
    refused("[1, 2] -> [1, 2 with fuel 8", &["store", "unclosed `[`"]);
    refused("[1] m [2, 3 -> [1] m [2, 3]", &["memory", "unclosed `[`"]);
    refused("[1] m [2, 3] -> [1] m [2, 3", &["memory", "unclosed `[`"]);
    refused("[1, [2] -> [1, 2]", &["unclosed `[`"]);
}

#[test]
fn an_unmatched_bracket_is_refused() {
    refused("1, 2] -> [1, 2]", &["store", "unmatched `]`"]);
    refused("[1, 2] -> 1, 2]", &["store", "unmatched `]`"]);
    refused("[1, 2]] -> [1, 2]", &["unmatched `]`"]);
    refused("[1, 2] -> [1, 2]]", &["unmatched `]`"]);
    refused("[1] m [2]] -> [1] m [2]", &["unmatched `]`"]);
    refused("[1] m [2] -> [1] m 2]", &["memory", "unmatched `]`"]);
}

#[test]
fn an_unknown_suffix_names_the_options() {
    let options = ["`with fuel N`", "`with budget N`", "`with horizon`"];
    refused("[1, 2] -> [1, 2] (fuel 64, budget 64)", &options);
    refused(
        "[1, 2] -> [1, 2] (fuel 64, budget 64)",
        &["(fuel 64, budget 64)"],
    );
    refused("[1, 2] -> stop SFuel (fuel 64)", &options);
    refused("[1, 2] -> [1, 2] fuel 64", &options);
    refused("[1, 2] -> [1, 2] with fuel 4 budget 8", &options);
    refused(
        "[1, 2] -> [1, 2] with gas 4",
        &["unknown run option `with gas`"],
    );
    refused("[1, 2] -> [1, 2] with", &["unknown run option"]);
    refused(
        "[1, 2] m [3] [4] -> [1, 2]",
        &["\"[4]\" after the start store"],
    );
}

#[test]
fn a_missing_or_repeated_value_is_refused() {
    refused(
        "[1] -> [1] with fuel",
        &["`with fuel` has no value", "`with fuel N`"],
    );
    refused("[1] -> [1] with budget", &["`with budget` has no value"]);
    refused(
        "[1] -> [1] with fuel with budget 8",
        &["`with fuel` has no value"],
    );
    refused(
        "[1] -> [1] with fuel x",
        &["`with fuel x`", "`with fuel N`"],
    );
    refused("[1] -> [1] with budget -1", &["`with budget -1`"]);
    refused("[1] -> [1] with fuel 4 with fuel 8", &["`with fuel` twice"]);
    refused(
        "[1] -> [1] with budget 4 with budget 4",
        &["`with budget` twice"],
    );
    refused(
        "[1] -> [1] with horizon with horizon",
        &["`with horizon` twice"],
    );
}

#[test]
fn a_bad_result_or_word_is_refused() {
    refused("[1] [1]", &["want `START -> RESULT`"]);
    refused("[1] -> stop", &["want `stop REASON`"]);
    refused("[1] -> stop 4", &["want `stop REASON`"]);
    refused("[1] -> [1,, 2]", &["is not a word"]);
    refused("[1] -> [0x1g]", &["is not a word"]);
    refused("[1] -> stop SAssert with horizon", &["with horizon"]);
}

#[test]
fn a_printed_result_is_read_strictly_too() {
    assert_eq!(
        outcome("[1, 2, 3] m [4]"),
        Ok(Outcome::Ok(vec![1, 2, 3, 4]))
    );
    assert_eq!(
        outcome(" stop SAssert "),
        Ok(Outcome::Stop("SAssert".into()))
    );
    assert!(outcome("[1, 2").unwrap_err().contains("unclosed `[`"));
    assert!(
        outcome("stop SFuel later")
            .unwrap_err()
            .contains("after the result")
    );
    assert!(store("[1] m [2").unwrap_err().contains("unclosed `[`"));
    assert!(store("[1]]").unwrap_err().contains("unmatched `]`"));
}

/// `recant run --store` takes the bare form, and a bracket there must match.
#[test]
fn a_bare_store_reads_and_a_stray_bracket_in_it_is_refused() {
    assert_eq!(store("0,0x10,0 m 5,6"), Ok(vec![0, 16, 0, 5, 6]));
    assert_eq!(store("[1, 2] m 3"), Ok(vec![1, 2, 3]));
    assert_eq!(store(""), Ok(Vec::new()));
    assert!(store("1,2]").unwrap_err().contains("unmatched `]`"));
    assert!(store("1,2 m [3").unwrap_err().contains("unclosed `[`"));
    assert!(store("1,,2").unwrap_err().contains("is not a word"));
}

//! Mistakes made in the real examples of spec/lang/examples, and the
//! diagnostics they must give (included by the tests that use them).

use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::parse_checked;
use recant_syntax::span::{Lines, Pos};

/// The source of example `name`.
pub fn example(name: &str) -> String {
    let path = format!(
        "{}/../../spec/lang/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).expect("example is readable")
}

/// Where a diagnostic must be: `(edit, lines after the edited line,
/// column)`, or the start of the file.
pub enum At {
    Edit(usize, i64, u32),
    Start,
}

/// One expected diagnostic: its code, where it is, the text of its span
/// and a part of its message.
pub struct Want {
    pub code: Code,
    pub at: At,
    pub text: &'static str,
    pub says: &'static str,
}

/// A shorthand for [`Want`].
pub fn want(code: Code, at: At, text: &'static str, says: &'static str) -> Want {
    Want {
        code,
        at,
        text,
        says,
    }
}

/// Make each edit `(from, to)` of example `name`, in order, on the first
/// line of code (not a comment) not edited yet that contains `from`;
/// expect exactly the diagnostics `want`, in order. The edited source and
/// its diagnostics.
pub fn expect(name: &str, edits: &[(&str, &str)], want: &[Want]) -> (String, Vec<Diagnostic>) {
    let mut lines: Vec<String> = example(name).lines().map(String::from).collect();
    let mut edited: Vec<usize> = Vec::new();
    for (from, to) in edits {
        let line = (0..lines.len())
            .find(|&i| {
                let code = lines[i].split("//").next().unwrap_or_default();
                !edited.contains(&i) && code.contains(from)
            })
            .unwrap_or_else(|| panic!("{name}: the edit {from:?} applies to no line of code"));
        lines[line] = lines[line].replacen(from, to, 1);
        edited.push(line);
    }
    let bad = lines.join("\n") + "\n";
    let ds = match parse_checked(&bad) {
        Ok(_) => panic!("{name}: {edits:?} is accepted"),
        Err(ds) => ds,
    };
    let idx = Lines::new(&bad);
    let got: Vec<String> = ds
        .iter()
        .map(|d| format!("{} {d}", idx.pos(d.span.start)))
        .collect();
    assert_eq!(ds.len(), want.len(), "{name}: {got:#?}");
    for (d, w) in ds.iter().zip(want) {
        let pos = match w.at {
            At::Edit(e, dl, col) => Pos {
                line: u32::try_from(i64::try_from(edited[e]).unwrap_or_default() + 1 + dl)
                    .unwrap_or_default(),
                col,
            },
            At::Start => Pos { line: 1, col: 1 },
        };
        assert_eq!(
            (d.code, idx.pos(d.span.start)),
            (w.code, pos),
            "{name}: {got:#?}"
        );
        assert_eq!(idx.text(d.span), w.text, "{name}: the span of {d}");
        assert!(d.message.contains(w.says), "{name}: {d}");
    }
    (bad, ds)
}

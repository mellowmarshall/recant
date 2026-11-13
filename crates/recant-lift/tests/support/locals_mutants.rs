//! #503's line mutants of `chacha20::initial_state` (its fourth re-check),
//! shared by the lifter's `tests/locals.rs` and recant-smt's
//! `tests/certs/locals.rs`; kept apart from `locals_ir.rs` (#509).

use super::locals_ir::{AT, KIND};

/// #503's fourth re-check: for every line of `initial_state` in `ir` (its
/// `define` line, its label, its body, its `}`), the IR with that line
/// changed three ways: a token more (` i32`, before any attachment), its
/// last token dropped, and its last operand (a name after the first, on a
/// body line) swapped for a constant expression (`getelementptr inbounds
/// (i8, ptr X, i64 0)`). Each is a line of no shape the gate allows, so
/// both readers refuse each one: (what, IR, the refusal's text).
pub fn line_mutants(ir: &str) -> Vec<(String, String, &'static str)> {
    let lines: Vec<&str> = ir.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(AT))
        .expect("define");
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("}");
    let swap = |k: usize, new: String| {
        let mut out = lines.clone();
        out[k] = &new;
        out.join("\n")
    };
    let shape = "a line of no allowed shape";
    let mut all = Vec::new();
    for (k, &line) in lines.iter().enumerate().take(end + 1).skip(start) {
        let (inst, tail) = line.find(", !").map_or((line, ""), |at| line.split_at(at));
        // the `define` line ends with ` {` or it is no module line kind
        // (#509's review), which the module's text rule refuses first
        let more = if inst.starts_with(' ') { shape } else { KIND };
        all.push((
            format!("line {} with a token more", k - start),
            swap(k, format!("{inst} i32{tail}")),
            more,
        ));
        let keep = match inst.chars().last() {
            Some(c) if "()[]{},:".contains(c) => inst.len() - 1,
            _ => inst
                .trim_end_matches(|c: char| !c.is_whitespace() && !"()[]{},:".contains(c))
                .len(),
        };
        let kept = &inst[..keep];
        // a dropped `)`, `]` or `}` leaves its line's brackets open, which
        // the module's text rule refuses first (#509's re-check)
        let open = |a: char, b: char| kept.matches(a).count() != kept.matches(b).count();
        let unbalanced = open('(', ')') || open('[', ']') || open('<', '>');
        let define = if inst.starts_with(' ') && !unbalanced {
            shape
        } else {
            KIND
        };
        all.push((
            format!("line {} with its last token dropped", k - start),
            swap(k, format!("{}{tail}", kept.trim_end())),
            define,
        ));
        let names: Vec<usize> = inst.match_indices(['%', '@']).map(|(i, _)| i).collect();
        if k > start + 1 && names.len() > 1 {
            let at = *names.last().expect("a name");
            let len = inst[at + 1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || "-$._".contains(c)))
                .unwrap_or(inst.len() - at - 1)
                + 1;
            let x = &inst[at..at + len];
            let new = format!(
                "{}getelementptr inbounds (i8, ptr {x}, i64 0){}{tail}",
                &inst[..at],
                &inst[at + len..]
            );
            all.push((
                format!("line {} with a constant expression operand", k - start),
                swap(k, new),
                "a constant expression operand",
            ));
        }
    }
    all
}

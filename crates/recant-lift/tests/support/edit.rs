//! A near miss of a real function's IR (#455): rustc's IR with one line
//! of one function changed. Every other line is rustc's own, so no IR is
//! written by hand.

/// `text` with `old` changed to `new` in the one line that holds it in
/// the function whose `define` line holds `at`.
pub fn edited(text: &str, at: &str, old: &str, new: &str) -> String {
    let (mut inside, mut hits) = (false, 0);
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if line.starts_with("define ") {
            inside = line.contains(at);
        }
        if inside && line.contains(old) {
            hits += line.matches(old).count();
            out.push_str(&line.replace(old, new));
        } else {
            out.push_str(line);
        }
        out.push('\n');
        if line == "}" {
            inside = false;
        }
    }
    assert_eq!(hits, 1, "`{old}` in the function of `{at}`");
    out
}

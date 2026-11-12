//! The near misses of the low-word `i64` form (#488) that reach its phi and
//! parameter checks: `quant::rounding_divide_by_pot`'s IR with one line
//! changed (and, for the parameter, its `define` line too). recant-lift's
//! `tests/low64.rs` and recant-smt's `tests/certs/low64.rs` read them both.

/// `text` with `old` changed to `new` in the one line that holds it in
/// the function whose `define` line holds `at`.
fn edited(text: &str, at: &str, old: &str, new: &str) -> String {
    let (mut inside, mut hits, mut out) = (false, 0, String::new());
    for line in text.lines() {
        if line.starts_with("define ") {
            inside = line.contains(at);
        }
        let hit = inside && line.contains(old);
        hits += usize::from(hit);
        out.push_str(&if hit {
            line.replace(old, new)
        } else {
            line.to_string()
        });
        out.push('\n');
        if line == "}" {
            inside = false;
        }
    }
    assert_eq!(hits, 1, "`{old}` in the function of `{at}`");
    out
}

const AT: &str = "rounding_divide_by_pot";

/// A diamond on the guard, ending at `pj:`.
const DIAMOND: &str = "  br i1 %spec.select.i.i, label %pa, label %pb\npa:\n  br label %pj\npb:\n  br label %pj\npj:\n";

/// Each near miss: what it is, and its IR.
pub fn phi_and_param(ir: &str) -> [(&'static str, String); 3] {
    let shl = "%notmask = shl nsw i64 -1, %1";
    let phi64 = format!(
        "%s = shl nsw i64 -1, %1\n  %w = shl nsw i64 -2, %1\n{DIAMOND}  %notmask = phi i64 [ %s, %pa ], [ %w, %pb ]"
    );
    let trunc = "%2 = trunc nsw i64 %notmask to i32";
    let phi32 = format!(
        "%t = trunc nsw i64 %notmask to i32\n{DIAMOND}  %2 = phi i32 [ %t, %pa ], [ %notmask, %pb ]"
    );
    let param = edited(ir, AT, "i32 noundef %0)", "i32 noundef %0, i64 noundef %n)");
    [
        ("a 64-bit phi", edited(ir, AT, shl, &phi64)),
        (
            "a 64-bit value into an i32 phi",
            edited(ir, AT, trunc, &phi32),
        ),
        (
            "an i64 parameter as the shift amount",
            edited(&param, AT, shl, "%notmask = shl nsw i64 -1, %n"),
        ),
    ]
}

/// The `zext` with the quoted empty name `%""` (which LLVM does not accept;
/// the checker's reading keeps it as a name, so its unnamed-instruction
/// check is reached).
pub fn unnamed(ir: &str) -> String {
    edited(
        ir,
        AT,
        "%1 = zext nneg i32 %0 to i64",
        "%\"\" = zext nneg i32 %0 to i64",
    )
}

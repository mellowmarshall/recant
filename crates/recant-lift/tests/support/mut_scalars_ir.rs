//! Results written through `&mut` scalars (#51): the fixture
//! `recant-lift-kernels/src/scalars.rs` compiled by rustc for RV32IM as the
//! crate `scalars`, its kernels' symbols, and its one-line near misses and
//! IR mutants (every other line is rustc's own). Shared between
//! `recant-lift/tests/lift/mut_scalars.rs` and
//! `recant-smt/tests/certs/mut_scalars.rs`.

/// The fixture's source file.
pub const SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/scalars.rs"
);

/// The kernels, by name: write-only out-parameters (`divmod10`, `ret
/// void`; `add_carry`, a returned word), read-modify-writes (`xorshift32`
/// and `lfsr8` with a returned word, `ema_q15` of an `i16`), and two
/// read-modify-write `&mut u16` (`fletcher16_byte`).
pub const KERNELS: [&str; 6] = [
    "divmod10",
    "add_carry",
    "xorshift32",
    "fletcher16_byte",
    "ema_q15",
    "lfsr8",
];

/// `scalars::<name>`'s symbol in `ir`.
pub fn sym(ir: &str, name: &str) -> String {
    let tail = format!("7scalars{}{name}(", name.len());
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&tail))
        .unwrap_or_else(|| panic!("no `define` of scalars::{name}"));
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// `ir` with `from` changed to `to` in the one line of `scalars::<name>`
/// that holds it.
pub fn edit(ir: &str, name: &str, (from, to): (&str, &str)) -> String {
    let s = format!("@{}(", sym(ir, name));
    let (mut inside, mut hits) = (false, 0);
    let mut out = String::with_capacity(ir.len());
    for line in ir.lines() {
        if line.starts_with("define ") {
            inside = line.contains(&s);
        }
        if inside && line.contains(from) {
            hits += line.matches(from).count();
            out.push_str(&line.replacen(from, to, 1));
        } else {
            out.push_str(line);
        }
        out.push('\n');
        if line == "}" {
            inside = false;
        }
    }
    assert_eq!(hits, 1, "`{from}` in scalars::{name}");
    out
}

/// A one-line edit of the real IR: what it is, the kernel read, the edit,
/// and the words both readers' refusals name.
pub type NearMiss = (
    &'static str,
    &'static str,
    (&'static str, &'static str),
    &'static [&'static str],
);

/// The near misses: a promise the parameter breaks (a store through
/// `readonly`, a load through `writeonly`), a parameter that escapes (an
/// integer of it, stored as a value), a parameter that is not an array no other
/// pointer reaches (no `noalias`, no `dereferenceable`, a nullable
/// size), a size short of the word, two `&mut` that alias (a word
/// stored twice), and a store of another width. Both readers refuse
/// each, naming the words given.
pub const NEAR_MISSES: [NearMiss; 10] = [
    (
        "a store through readonly",
        "xorshift32",
        (
            "noundef align 4 captures",
            "noundef readonly align 4 captures",
        ),
        &["store through `readonly` pointer parameter `%state`"],
    ),
    (
        "a load through writeonly",
        "ema_q15",
        (
            "noundef align 2 captures",
            "noundef writeonly align 2 captures",
        ),
        &["load through `writeonly` pointer parameter `%acc`"],
    ),
    (
        "a parameter converted to an integer",
        "xorshift32",
        ("%_2 = shl i32 %0, 13", "%_2 = ptrtoint ptr %state to i32"),
        &["ptrtoint"],
    ),
    (
        "a parameter stored through another",
        "divmod10",
        (
            "store i32 %0, ptr %q, align 4",
            "store ptr %r, ptr %q, align 4",
        ),
        &["store ptr"],
    ),
    (
        "no noalias on the second of two",
        "fletcher16_byte",
        (
            "ptr noalias nofree noundef align 2 captures(none) dereferenceable(2) %s2",
            "ptr nofree noundef align 2 captures(none) dereferenceable(2) %s2",
        ),
        &["`%s2`", "noalias"],
    ),
    (
        "no dereferenceable",
        "xorshift32",
        (" dereferenceable(4) %state", " %state"),
        &["`%state`", "dereferenceable"],
    ),
    (
        "a nullable size",
        "lfsr8",
        ("dereferenceable(1)", "dereferenceable_or_null(1)"),
        &["dereferenceable_or_null"],
    ),
    (
        "a size short of the word",
        "add_carry",
        (
            "dereferenceable(4) initializes((0, 4)) %cout",
            "dereferenceable(2) initializes((0, 4)) %cout",
        ),
        &["an `i32` access at byte 0 of `%cout` (2 bytes)"],
    ),
    (
        "two &mut that alias",
        "fletcher16_byte",
        ("store i16 %1, ptr %s2", "store i16 %1, ptr %s1"),
        &["a word stored twice"],
    ),
    (
        "a store of another width",
        "ema_q15",
        (
            "store i16 %1, ptr %acc, align 2",
            "store i32 %_4, ptr %acc, align 2",
        ),
        &["`%acc`", "i32"],
    ),
];

/// IR mutants that both readers read: one operation changed (a divisor,
/// a shift, a modulus, a constant, a compare), so the lift runs but
/// differs from native code; the kernel and the edit.
pub const MUTANTS: [(&str, (&str, &str)); 6] = [
    ("divmod10", ("udiv i32 %n, 10", "udiv i32 %n, 9")),
    ("add_carry", ("%_0.1.i2 = icmp ult", "%_0.1.i2 = icmp ule")),
    ("xorshift32", ("shl i32 %0, 13", "shl i32 %0, 12")),
    (
        "fletcher16_byte",
        ("%b = urem i32 %_10, 255", "%b = urem i32 %_10, 256"),
    ),
    ("ema_q15", ("lshr i32 %_4, 3", "lshr i32 %_4, 2")),
    ("lfsr8", ("i8 0, i8 -72", "i8 0, i8 -71")),
];

/// Near misses whose access reaches the parameter through a
/// `getelementptr` step: the kernel, the step (the access made through a
/// `%p` at byte 0 of the parameter, one line added), the parameter's
/// promise, and the words both refusals name. With the step alone the
/// kernel is read and lifted; with the promise as well it is refused.
pub type StepNearMiss = (
    &'static str,
    (&'static str, &'static str),
    (&'static str, &'static str),
    &'static str,
);

pub const STEP_NEAR_MISSES: [StepNearMiss; 2] = [
    (
        "xorshift32",
        (
            "store i32 %3, ptr %state, align 4",
            "%p = getelementptr inbounds nuw i8, ptr %state, i32 0\n  store i32 %3, ptr %p, align 4",
        ),
        (
            "noundef align 4 captures",
            "noundef readonly align 4 captures",
        ),
        "store through `readonly` pointer parameter `%state`",
    ),
    (
        "ema_q15",
        (
            "%_7 = load i16, ptr %acc, align 2",
            "%p = getelementptr inbounds nuw i8, ptr %acc, i32 0\n  %_7 = load i16, ptr %p, align 2",
        ),
        (
            "noundef align 2 captures",
            "noundef writeonly align 2 captures",
        ),
        "load through `writeonly` pointer parameter `%acc`",
    ),
];

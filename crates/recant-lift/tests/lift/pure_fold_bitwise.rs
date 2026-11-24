//! Tests for the 9-node bitwise pure-fold cap (#779): a 9-node tree of
//! only `^`, `&`, `|`, and shifts folds into its single consumer only when
//! the walk holds `>= 29` variables (the scalar module spills) and the
//! instruction has no in-place narrow `xor` form. Each test pads the
//! signature with unused `i32` inputs to set that pressure.

const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;

/// `, i32 noundef %p0, ..., %p{n-1}`: `n` unused inputs.
fn pad(n: usize) -> String {
    (0..n).map(|k| format!(", i32 noundef %p{k}")).collect()
}

/// SHA-256 `Maj`, `%maj = ((a ^ b) & c) ^ (a & b)` (9 AST nodes, depth 3,
/// as in `sha256::compress`), with one live use in an `add` consumer, and
/// `inputs` inputs in all.
fn maj_ir(inputs: usize) -> String {
    let p = pad(inputs - 4);
    format!(
        "{DL}\ndefine noundef i32 @maj(i32 noundef %a, i32 noundef %b, \
         i32 noundef %c, i32 noundef %d{p}) unnamed_addr {{\nstart:\n  \
         %x = xor i32 %a, %b\n  %t1 = and i32 %x, %c\n  \
         %t2 = and i32 %a, %b\n  %maj = xor i32 %t1, %t2\n  \
         %out = add i32 %maj, %d\n  ret i32 %out\n}}\n"
    )
}

/// [`maj_ir`] with `%maj` returned directly: the `Term::Ret` arm.
fn maj_ret_ir(inputs: usize) -> String {
    let p = pad(inputs - 3);
    format!(
        "{DL}\ndefine noundef i32 @maj_ret(i32 noundef %a, i32 noundef %b, \
         i32 noundef %c{p}) unnamed_addr {{\nstart:\n  \
         %x = xor i32 %a, %b\n  %t1 = and i32 %x, %c\n  \
         %t2 = and i32 %a, %b\n  %maj = xor i32 %t1, %t2\n  \
         ret i32 %maj\n}}\n"
    )
}

/// `%e = (a + b) - ((a * c) + d)`: 9 AST nodes, depth 3, one live use in a
/// `xor` consumer, so only the node cap rejects it. Every input stays live
/// past `%e`, so `%e` cannot update an input in place.
fn arith_ir(inputs: usize) -> String {
    let p = pad(inputs - 4);
    format!(
        "{DL}\ndefine noundef i32 @arith9(i32 noundef %a, i32 noundef %b, \
         i32 noundef %c, i32 noundef %d{p}) unnamed_addr {{\nstart:\n  \
         %s = add i32 %a, %b\n  %p = mul i32 %a, %c\n  \
         %q = add i32 %p, %d\n  %e = sub i32 %s, %q\n  \
         %x1 = xor i32 %e, %a\n  %x2 = xor i32 %x1, %b\n  \
         %x3 = xor i32 %x2, %c\n  %out = xor i32 %x3, %d\n  \
         ret i32 %out\n}}\n"
    )
}

/// An `aes128::sbox`-style byte chain: `%x1 = x0 ^ rotl(y, 3)` (9 AST
/// nodes: the rotation a `shl` masked by `& 0xff`, an `lshr`, an `or`) then
/// `%x2 = x1 ^ rotl(y, 4)`. `%x0` dies at `%x1` and `rotl(y, 3)` does not
/// read it, so `%x1` has the in-place narrow form `x0 ^= rotl(y, 3)`.
fn sbox_ir(inputs: usize) -> String {
    let p = pad(inputs - 2);
    format!(
        "{DL}\ndefine noundef i8 @sbox(i8 noundef %x0, i8 noundef %y{p}) \
         unnamed_addr {{\nstart:\n  %h3 = shl i8 %y, 3\n  \
         %l3 = lshr i8 %y, 5\n  %r3 = or i8 %h3, %l3\n  \
         %x1 = xor i8 %x0, %r3\n  %h4 = shl i8 %y, 4\n  \
         %l4 = lshr i8 %y, 4\n  %r4 = or i8 %h4, %l4\n  \
         %x2 = xor i8 %x1, %r4\n  ret i8 %x2\n}}\n"
    )
}

const WORDS: [[u32; 4]; 5] = [
    [0, 0, 0, 0],
    [1, 2, 3, 4],
    [0xffff_ffff, 0x1234_5678, 0x9abc_def0, 7],
    [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a],
    [42, 99, 0x8000_0000, 0xdead_beef],
];

/// Run `l` forward and backward on [`WORDS`] (the padding inputs set to
/// `k + 1`) against `want`.
fn check_runs(l: &recant_lift::Lifted, want: impl Fn([u32; 4]) -> u32) {
    let c = l.checked().expect("wf");
    for x in WORDS {
        let mut words = x.to_vec();
        words.extend((4..l.inputs.len()).map(|k| k as u32 + 1));
        let start = l.store(&words);
        let fwd = recant_mir::ir::Dir::Forward;
        let end = recant_mir::interp::run(&c, fwd, 4, 0, &start).expect("ok");
        assert_eq!(end[l.outputs[0]], want(x), "{x:?}");
        let bwd = recant_mir::ir::Dir::Backward;
        let back = recant_mir::interp::run(&c, bwd, 4, 0, &end).expect("ok");
        assert_eq!(back, start, "backward {x:?}");
    }
}

fn maj(a: u32, b: u32, c: u32) -> u32 {
    ((a ^ b) & c) ^ (a & b)
}

#[test]
fn bitwise_nine_node_maj_folds_pure_at_29_inputs() {
    let l = recant_lift::lift(&maj_ir(29), "maj").expect("lifts");
    assert_eq!(l.inputs.len(), 29, "unused inputs stay inputs");
    for n in ["x", "t1", "t2", "maj"] {
        assert!(!l.values.contains_key(n), "`%{n}` folds pure");
    }
    assert_eq!(l.stats.ancillas, 0, "no ancilla for the 9-node `Maj`");
    check_runs(&l, |[a, b, c, d]| maj(a, b, c).wrapping_add(d));
}

#[test]
fn bitwise_nine_node_maj_keeps_ancilla_at_28_inputs() {
    let l = recant_lift::lift(&maj_ir(28), "maj").expect("lifts");
    assert_eq!(l.inputs.len(), 28);
    assert!(
        l.values.contains_key("maj"),
        "below 29 variables `%maj` keeps its ancilla"
    );
    assert_eq!(l.stats.ancillas, 1, "`%maj` allocates one ancilla");
    check_runs(&l, |[a, b, c, d]| maj(a, b, c).wrapping_add(d));
}

#[test]
fn arithmetic_nine_node_tree_keeps_ancilla_at_29_inputs() {
    let l = recant_lift::lift(&arith_ir(29), "arith9").expect("lifts");
    assert_eq!(l.inputs.len(), 29);
    assert!(
        l.values.contains_key("e"),
        "the 9-node arithmetic `%e` keeps its own variable"
    );
    assert!(l.stats.ancillas >= 1, "`%e` allocates an ancilla");
    check_runs(&l, |[a, b, c, d]| {
        a.wrapping_add(b)
            .wrapping_sub(a.wrapping_mul(c).wrapping_add(d))
            ^ a
            ^ b
            ^ c
            ^ d
    });
}

#[test]
fn narrow_xor_with_in_place_form_does_not_fold_at_29_inputs() {
    let l = recant_lift::lift(&sbox_ir(29), "sbox").expect("lifts");
    assert_eq!(l.inputs.len(), 29);
    let x0 = l.program.vars[0].text.clone();
    assert_eq!(
        l.values.get("x1"),
        Some(&x0),
        "`%x1` updates `%x0`'s variable in place: {:?}",
        l.values
    );
    let c = l.checked().expect("wf");
    for (x, y) in [(0u8, 0u8), (1, 2), (0x63, 0x9c), (0x80, 0x01), (0xff, 0x5a)] {
        let mut words = vec![u32::from(x), u32::from(y)];
        words.extend((2..29).map(|k| k as u32));
        let start = l.store(&words);
        let fwd = recant_mir::ir::Dir::Forward;
        let end = recant_mir::interp::run(&c, fwd, 4, 0, &start).expect("ok");
        let want = x ^ y.rotate_left(3) ^ y.rotate_left(4);
        assert_eq!(end[l.outputs[0]], u32::from(want), "{x:#x} {y:#x}");
        let bwd = recant_mir::ir::Dir::Backward;
        let back = recant_mir::interp::run(&c, bwd, 4, 0, &end).expect("ok");
        assert_eq!(back, start, "backward {x:#x} {y:#x}");
    }
}

/// [`maj_ir`] with `%c` shifted (`%cs = lshr i32 %c, 1`): 10 AST nodes,
/// depth 3, bitwise-only, one live use in `add`, so only the 9-node cap
/// rejects `%maj10`.
fn maj10_ir(inputs: usize) -> String {
    let p = pad(inputs - 4);
    format!(
        "{DL}\ndefine noundef i32 @maj10(i32 noundef %a, i32 noundef %b, \
         i32 noundef %c, i32 noundef %d{p}) unnamed_addr {{\nstart:\n  \
         %cs = lshr i32 %c, 1\n  %x = xor i32 %a, %b\n  \
         %t1 = and i32 %x, %cs\n  %t2 = and i32 %a, %b\n  \
         %maj10 = xor i32 %t1, %t2\n  %out = add i32 %maj10, %d\n  \
         ret i32 %out\n}}\n"
    )
}

#[test]
fn bitwise_nine_node_maj_folds_into_return_only_at_29_inputs() {
    let l = recant_lift::lift(&maj_ret_ir(29), "maj_ret").expect("lifts");
    assert!(!l.values.contains_key("maj"), "`%maj` folds into `ret`");
    assert_eq!(l.stats.ancillas, 0);
    check_runs(&l, |[a, b, c, _]| maj(a, b, c));
    let l = recant_lift::lift(&maj_ret_ir(28), "maj_ret").expect("lifts");
    assert!(l.values.contains_key("maj"), "28 inputs: `%maj` keeps it");
    check_runs(&l, |[a, b, c, _]| maj(a, b, c));
}

#[test]
fn bitwise_ten_node_tree_keeps_ancilla_at_29_inputs() {
    let l = recant_lift::lift(&maj10_ir(29), "maj10").expect("lifts");
    assert_eq!(l.inputs.len(), 29);
    assert!(
        l.values.contains_key("maj10"),
        "10-node bitwise `%maj10` exceeds the 9-node cap and keeps its ancilla"
    );
    assert_eq!(l.stats.ancillas, 1, "`%maj10` allocates one ancilla");
    check_runs(&l, |[a, b, c, d]| maj(a, b, c >> 1).wrapping_add(d));
}

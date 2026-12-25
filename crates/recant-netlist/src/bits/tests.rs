use super::*;

fn word(g: &mut Graph, var: usize, w: usize) -> Word {
    (0..w).map(|i| g.input(var, i)).collect()
}

fn value(w: &[Bit], vals: &[bool]) -> u32 {
    w.iter()
        .enumerate()
        .map(|(i, b)| u32::from(b.value(vals)) << i)
        .sum()
}

#[test]
fn ripple_adds_and_subtracts_and_wiring_moves_bits() {
    let mut g = Graph::default();
    let (x, y) = (word(&mut g, 0, 4), word(&mut g, 1, 4));
    let sum = ripple(&mut g, &x, &y, false);
    let ny: Word = y.iter().map(|b| !*b).collect();
    let diff = ripple(&mut g, &x, &ny, true);
    for a in 0..16u32 {
        for b in 0..16u32 {
            let vals = g.eval(&|v, i| [a, b][v] >> i & 1 == 1);
            assert_eq!(value(&sum, &vals), (a + b) & 15, "{a} + {b}");
            assert_eq!(value(&diff, &vals), a.wrapping_sub(b) & 15, "{a} - {b}");
        }
    }
    let mut g = Graph::default();
    let x = word(&mut g, 0, 32);
    let v = 0x8000_0001u32;
    let vals = g.eval(&|_, i| v >> i & 1 == 1);
    assert_eq!(value(&rotl(&x, 7), &vals), v.rotate_left(7));
    assert_eq!(value(&shift(&x, ShiftOp::Right, 25), &vals), v >> 25);
    assert_eq!(value(&shift(&x, ShiftOp::Left, 7), &vals), v << 7);
}

#[test]
fn rotl_and_shift_handle_empty_and_large_shift_counts() {
    assert!(rotl(&[], 0).is_empty());
    assert!(rotl(&[], 7).is_empty());
    assert!(rotl(&[], usize::MAX).is_empty());
    assert!(shift(&[], ShiftOp::Left, 0).is_empty());
    assert!(shift(&[], ShiftOp::Right, u32::MAX).is_empty());

    let mut g = Graph::default();
    let x = word(&mut g, 0, 4);
    let zero = vec![Bit::Const(false); 4];
    assert_eq!(shift(&x, ShiftOp::Left, u32::MAX), zero);
    assert_eq!(shift(&x, ShiftOp::Right, u32::MAX), zero);
    assert_eq!(shift(&x, ShiftOp::Right, 4), zero);
    assert_eq!(shift(&x, ShiftOp::Right, 0), x);
    assert_eq!(shift(&x, ShiftOp::Left, 0), x);
}

#[test]
fn word_add_and_sub_cancel_without_new_gates() {
    let mut g = Graph::default();
    let a = word(&mut g, 0, 4);
    let b = word(&mut g, 1, 4);
    let mut ctx = ExpandCtx {
        g: &mut g,
        procs: &[],
        stack: Vec::new(),
        width: 4,
        block_steps: 0,
        add_cancel: HashMap::new(),
        sub_cancel: HashMap::new(),
    };
    let sum = ctx.word_add(&a, &b);
    let after_add = ctx.g.nodes.len();
    assert_eq!(ctx.word_sub(&sum, &b), a);
    assert_eq!(ctx.word_sub(&sum, &a), b);
    assert_eq!(ctx.g.nodes.len(), after_add);
    let diff = ctx.word_sub(&a, &b);
    let after_sub = ctx.g.nodes.len();
    assert_eq!(ctx.word_add(&diff, &b), a);
    assert_eq!(ctx.word_add(&b, &diff), a);
    assert_eq!(ctx.g.nodes.len(), after_sub);
}

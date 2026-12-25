use super::*;

#[test]
fn folding_keeps_the_functions() {
    let mut g = Graph::default();
    let (a, b, c) = (g.input(0, 0), g.input(0, 1), g.input(0, 2));
    let bits = [a, b, c, !a, Bit::Const(false), Bit::Const(true)];
    let mut cases = Vec::new();
    for &x in &bits {
        for &y in &bits {
            cases.push(([x, y, y], 0, g.xor(x, y)));
            cases.push(([x, y, y], 1, g.and(x, y)));
            cases.push(([x, y, y], 2, g.or(x, y)));
            for &z in &bits {
                cases.push(([x, y, z], 3, g.mux(x, y, z)));
            }
        }
    }
    for v in 0..8u32 {
        let vals = g.eval(&|_, bit| v >> bit & 1 == 1);
        for (ins, f, out) in &cases {
            let [x, y, z] = ins.map(|b| b.value(&vals));
            let want = match f {
                0 => x != y,
                1 => x && y,
                2 => x || y,
                _ => {
                    if x {
                        y
                    } else {
                        z
                    }
                }
            };
            assert_eq!(out.value(&vals), want, "{ins:?} f{f}");
        }
    }
    for n in &g.nodes {
        if let Gate::Op { ins, .. } = &n.gate {
            assert!(ins.iter().all(|b| matches!(b, Bit::Node { .. })));
        }
    }
}

#[test]
fn an_or_of_selects_is_a_mux() {
    let mut g = Graph::default();
    let (s, x, y, t) = (g.input(0, 0), g.input(1, 0), g.input(2, 0), g.input(3, 0));
    let (sx, ys) = (g.and(s, x), g.and(y, !s));
    let m = g.or(sx, ys);
    let Bit::Node { id, inv: false } = m else {
        panic!("{m:?}")
    };
    let want = Gate::Op {
        op: Op::Mux,
        ins: vec![s, x, y],
    };
    assert_eq!(g.nodes[id].gate, want);
    let tx = g.and(t, x);
    let o = g.or(tx, ys);
    for v in 0..16u32 {
        let vals = g.eval(&|var, _| v >> var & 1 == 1);
        let [s, x, y, t] = [0, 1, 2, 3].map(|i| v >> i & 1 == 1);
        assert_eq!(m.value(&vals), if s { x } else { y }, "{v}");
        assert_eq!(o.value(&vals), t && x || !s && y, "{v}");
    }
    assert!(!g.nodes.iter().skip(id + 1).any(|n| n.gate == want));
}

#[test]
fn equal_gates_are_one_node() {
    let mut g = Graph::default();
    let (a, b) = (g.input(0, 0), g.input(1, 0));
    let x = g.and(a, b);
    g.half = Half::Reverse;
    assert_eq!(g.and(a, b), x);
    assert_eq!(g.xor(x, g.clone().and(a, b)), Bit::Const(false));
    let n = g.nodes.len();
    assert_ne!(g.and(b, a), x);
    assert_ne!(g.and(a, !b), x);
    assert_ne!(g.xor(a, b), x);
    assert_eq!(g.nodes.len(), n + 3);
    assert_eq!(g.nodes[n].half, Half::Reverse);
}

#[test]
fn an_xor_undoes_its_own_input() {
    let mut g = Graph::default();
    let (c, t, u) = (g.input(0, 0), g.input(1, 0), g.input(2, 0));
    let x = g.xor(c, t);
    let n = g.nodes.len();
    let cases = [
        (x, t, c),
        (t, x, c),
        (x, c, t),
        (!x, t, !c),
        (x, !t, !c),
        (!t, !x, c),
    ];
    for (a, b, want) in cases {
        assert_eq!(g.xor(a, b), want, "{a:?} {b:?}");
    }
    assert_eq!(g.nodes.len(), n);
    let y = g.xor(x, u);
    assert_eq!(g.nodes.len(), n + 1);
    for v in 0..8u32 {
        let vals = g.eval(&|var, _| v >> var & 1 == 1);
        for (a, b, want) in cases {
            assert_eq!(a.value(&vals) != b.value(&vals), want.value(&vals), "{v}");
        }
        assert_eq!(y.value(&vals), (v.count_ones() & 1) == 1, "{v}");
    }
}

#[test]
fn eval_matches_op_eval_across_all_ops() {
    let mut g = Graph::default();
    let ins: Vec<Bit> = (0..5).map(|i| g.input(i, 0)).collect();
    let gates = [
        (Op::Buf, vec![ins[0]]),
        (Op::And, vec![ins[0], ins[1]]),
        (Op::Xor, vec![ins[0], !ins[1]]),
        (Op::Mux, vec![ins[0], ins[1], ins[2]]),
        (Op::Select(0), vec![ins[0]]),
        (Op::Select(1), ins[..3].to_vec()),
        (Op::Select(2), ins.clone()),
    ];
    for (op, args) in gates {
        g.nodes.push(Node {
            gate: Gate::Op { op, ins: args },
            half: Half::Forward,
        });
    }
    for v in 0..32u32 {
        let vals = g.eval(&|var, _| v >> var & 1 == 1);
        for (id, n) in g.nodes.iter().enumerate() {
            if let Gate::Op { op, ins } = &n.gate {
                let x: Vec<bool> = ins.iter().map(|b| b.value(&vals)).collect();
                assert_eq!(vals[id], op.eval(&x), "{op:?} {v}");
            }
        }
    }
}

use crate::emit;
use crate::expr::c as expr_c;
use crate::vars::Vars;
use crate::wide_forms;
use crate::wide_fuse::mul128_pair;
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, Fork, Instr, Label, Lane, Link, MemOp, Module, Proc, Region, ShiftOp,
    UpdateOp, Value, Values, WideOp,
};
use std::sync::Arc;

fn v(n: u32) -> Value {
    Value(n)
}

fn vals(vs: &[u32]) -> Values {
    vs.iter().copied().map(Value).collect()
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Bin(op, Box::new(a), Box::new(b))
}

fn upd(op: UpdateOp, dst: u32, src: u32, e: Expr) -> Instr {
    Instr::Update {
        op,
        dst: v(dst),
        src: v(src),
        e,
    }
}

fn proc_one(name: &str, head: Values, body: Vec<Instr>, tail: Values) -> Proc {
    Proc {
        borrowed: Vec::new(),
        name: name.into(),
        blocks: vec![Arc::new(Block {
            head: Link::Ends(head),
            body,
            tail: Link::Ends(tail),
        })],
    }
}

fn if_fork(cond: Expr, t: u32, e: u32, vs: &[u32]) -> Link {
    Link::Fork(Fork {
        region: Region::If,
        cond,
        labels: [Label(t), Label(e)],
        values: vals(vs),
    })
}

fn cswap_blocks(nvars: u32, hist: u32, less: u32, greater: u32, signed: bool) -> Vec<Arc<Block>> {
    let base: Vec<u32> = (0..nvars).collect();
    let h1 = nvars;
    let h2 = nvars + 1;
    let l1 = nvars + 2;
    let g1 = nvars + 3;
    let cmp = if signed {
        bin(
            BinOp::Lt,
            bin(BinOp::Xor, Expr::Val(v(less)), Expr::Lit(wide_forms::SIGN)),
            bin(
                BinOp::Xor,
                Expr::Val(v(greater)),
                Expr::Lit(wide_forms::SIGN),
            ),
        )
    } else {
        bin(BinOp::Lt, Expr::Val(v(less)), Expr::Val(v(greater)))
    };
    let mut after = base.clone();
    after[hist as usize] = h2;
    let bit = bin(BinOp::And, Expr::Val(v(h2)), Expr::Lit(1));
    let next_base: Vec<u32> = (nvars + 4..nvars + 4 + nvars).collect();
    let then_in: Vec<u32> = (nvars + 4 + nvars..nvars + 4 + 2 * nvars).collect();
    let else_in: Vec<u32> = (nvars + 4 + 2 * nvars..nvars + 4 + 3 * nvars).collect();
    let mut then_out = then_in.clone();
    then_out[less as usize] = l1;
    then_out[greater as usize] = g1;
    vec![
        Arc::new(Block {
            head: Link::Ends(vals(&base)),
            body: vec![
                upd(UpdateOp::Rotl, h1, hist, Expr::Lit(1)),
                upd(UpdateOp::Xor, h2, h1, cmp),
            ],
            tail: if_fork(bit, 0, 1, &after),
        }),
        Arc::new(Block {
            head: Link::Jump(Label(0), vals(&then_in)),
            body: vec![Instr::Swap {
                dst: (v(l1), v(g1)),
                src: (v(then_in[less as usize]), v(then_in[greater as usize])),
            }],
            tail: Link::Jump(Label(2), vals(&then_out)),
        }),
        Arc::new(Block {
            head: Link::Jump(Label(1), vals(&else_in)),
            body: Vec::new(),
            tail: Link::Jump(Label(3), vals(&else_in)),
        }),
        Arc::new(Block {
            head: if_fork(
                bin(
                    BinOp::And,
                    Expr::Val(v(next_base[hist as usize])),
                    Expr::Lit(1),
                ),
                2,
                3,
                &next_base,
            ),
            body: Vec::new(),
            tail: Link::Ends(vals(&next_base)),
        }),
    ]
}

fn fn_slice<'a>(c: &'a str, name: &str) -> &'a str {
    let head = format!("{name}(uint32_t *restrict v)\n{{");
    let start = c.find(&head).unwrap_or_else(|| panic!("no {name} in {c}"));
    let rest = &c[start..];
    let end = rest.find("\n}\n").expect("function end");
    &rest[..end + 3]
}

#[test]
fn restrict_memory_pointer_emits_only_without_memory_callees() {
    let helper = proc_one(
        "helper",
        vals(&[0, 1]),
        vec![Instr::Mem {
            op: MemOp::Xor,
            dst: v(2),
            src: v(0),
            addr: Expr::Val(v(1)),
        }],
        vals(&[2, 1]),
    );
    let main = proc_one(
        "main",
        vals(&[0, 1]),
        vec![
            Instr::Mem {
                op: MemOp::Xor,
                dst: v(2),
                src: v(0),
                addr: Expr::Lit(0),
            },
            Instr::Call {
                dir: Dir::Forward,
                proc: 0,
                args: vals(&[2, 1]),
                results: vals(&[3, 4]),
            },
        ],
        vals(&[3, 4]),
    );
    let m = Module {
        vars: vec!["x".into(), "i".into()],
        procs: vec![helper],
        main,
    };
    let c = emit(&m, 8).expect("emits");
    let helper_f = fn_slice(&c, "rc_p0_f");
    let main_f = fn_slice(&c, "rc_main_f");
    assert!(
        helper_f.contains("uint32_t *restrict m = rc_m;"),
        "{helper_f}"
    );
    assert!(helper_f.contains("m[rc_a]"), "{helper_f}");
    assert!(!helper_f.contains("rc_m["), "{helper_f}");
    assert!(!main_f.contains("uint32_t *restrict m = rc_m;"), "{main_f}");
    assert!(main_f.contains("const uint32_t rc_a = 0u;"), "{main_f}");
    assert!(helper_f.contains("rc_addr(v[1])"), "{helper_f}");
}

#[test]
fn cswap_run_lowers_unsigned_and_signed_proc_calls_branchlessly() {
    let p0 = Proc {
        borrowed: Vec::new(),
        name: "cs_u".into(),
        blocks: cswap_blocks(4, 3, 1, 0, false),
    };
    let p1 = Proc {
        borrowed: Vec::new(),
        name: "cs_s".into(),
        blocks: cswap_blocks(4, 3, 2, 1, true),
    };
    let main = proc_one(
        "main",
        vals(&[0, 1, 2, 3]),
        vec![
            Instr::Call {
                dir: Dir::Forward,
                proc: 0,
                args: vals(&[0, 1, 2, 3]),
                results: vals(&[4, 5, 6, 7]),
            },
            Instr::Call {
                dir: Dir::Forward,
                proc: 1,
                args: vals(&[4, 5, 6, 7]),
                results: vals(&[8, 9, 10, 11]),
            },
        ],
        vals(&[8, 9, 10, 11]),
    );
    let m = Module {
        vars: vec!["a".into(), "b".into(), "c".into(), "h".into()],
        procs: vec![p0, p1],
        main,
    };
    let c = emit(&m, 0).expect("emits");
    let main_f = fn_slice(&c, "rc_main_f");
    assert!(main_f.contains("if (v[3] == 0u) {"), "{main_f}");
    assert!(
        main_f.contains("rc_h |= (uint32_t)(rc_b < rc_a) << 1u;"),
        "{main_f}"
    );
    assert!(
        main_f.contains("const int32_t rc_a = (int32_t)v[1], rc_b = (int32_t)v[2];"),
        "{main_f}"
    );
    assert!(main_f.contains("} else {"), "{main_f}");
    assert!(main_f.contains("rc_p0_f(v);"), "{main_f}");
    assert!(main_f.contains("rc_p1_f(v);"), "{main_f}");
}

#[test]
fn mul128_pair_fuses_signed_and_unsigned_in_both_orders_and_rejects_overlap() {
    let a = [Expr::Val(v(0)), Expr::Val(v(1))];
    let b = [Expr::Val(v(2)), Expr::Val(v(3))];
    let [mul_lo, mul_hi] = wide_forms::mul(a.clone(), b.clone());
    let wide_args = Box::new([a[0].clone(), a[1].clone(), b[0].clone(), b[1].clone()]);
    let slo = Expr::Wide(
        Lane {
            op: WideOp::SMulHi,
            hi: false,
        },
        wide_args.clone(),
    );
    let shi = Expr::Wide(
        Lane {
            op: WideOp::SMulHi,
            hi: true,
        },
        wide_args,
    );
    let body = vec![
        upd(UpdateOp::Xor, 8, 4, mul_lo.clone()),
        upd(UpdateOp::Xor, 9, 5, mul_hi.clone()),
        upd(UpdateOp::Xor, 10, 6, slo.clone()),
        upd(UpdateOp::Xor, 11, 7, shi.clone()),
    ];
    let p = proc_one(
        "m",
        vals(&[0, 1, 2, 3, 4, 5, 6, 7]),
        body.clone(),
        vals(&[0, 1, 2, 3, 8, 9, 10, 11]),
    );
    let vars = Vars::of(&p, 8).expect("vars");
    let fwd = mul128_pair(
        [&body[0], &body[1], &body[2], &body[3]],
        &vars,
        &crate::scratch::Locals::none(),
    )
    .expect("fwd")
    .expect("fuses forward");
    assert!(
        fwd.contains("rc_smul128(rc_get64(v + 0), rc_get64(v + 2), &rc_hi)"),
        "{fwd}"
    );
    assert!(
        fwd.contains(
            "const uint64_t rc_x0 = rc_get64(v + 4) ^ rc_lo, rc_x1 = rc_get64(v + 6) ^ rc_hi;"
        ),
        "{fwd}"
    );
    assert!(fwd.contains("rc_put64(v + 4, rc_x0);"), "{fwd}");
    assert!(fwd.contains("rc_put64(v + 6, rc_x1);"), "{fwd}");

    let rev = mul128_pair(
        [&body[2], &body[3], &body[0], &body[1]],
        &vars,
        &crate::scratch::Locals::none(),
    )
    .expect("rev")
    .expect("fuses reversed order");
    assert_eq!(rev, fwd);

    let overlap = [
        upd(UpdateOp::Xor, 8, 4, mul_lo),
        upd(UpdateOp::Xor, 9, 5, mul_hi),
        upd(UpdateOp::Xor, 10, 4, slo),
        upd(UpdateOp::Xor, 11, 5, shi),
    ];
    assert!(
        mul128_pair(
            [&overlap[0], &overlap[1], &overlap[2], &overlap[3]],
            &vars,
            &crate::scratch::Locals::none(),
        )
        .expect("ok")
        .is_none()
    );
}

#[test]
fn expr_simplifies_algebraic_identities_double_negation_and_sign_ext_safely() {
    let p = proc_one("e", vals(&[0, 1]), Vec::new(), vals(&[0, 1]));
    let vars = Vars::of(&p, 2).expect("vars");
    let x = Expr::Val(v(0));
    let y = Expr::Val(v(1));
    assert_eq!(
        expr_c(&bin(BinOp::And, x.clone(), Expr::Lit(0)), &vars).unwrap(),
        "0u"
    );
    assert_eq!(
        expr_c(&bin(BinOp::Or, x.clone(), Expr::Lit(0)), &vars).unwrap(),
        "v[0]"
    );
    assert_eq!(
        expr_c(&bin(BinOp::Xor, x.clone(), Expr::Lit(0)), &vars).unwrap(),
        "v[0]"
    );
    assert_eq!(
        expr_c(&bin(BinOp::And, x.clone(), Expr::Lit(u32::MAX)), &vars).unwrap(),
        "v[0]"
    );
    assert_eq!(
        expr_c(&bin(BinOp::Or, x.clone(), Expr::Lit(u32::MAX)), &vars).unwrap(),
        "4294967295u"
    );
    assert_eq!(
        expr_c(&Expr::Shift(ShiftOp::Left, Box::new(x.clone()), 0), &vars).unwrap(),
        "v[0]"
    );
    assert_eq!(
        expr_c(&Expr::Shift(ShiftOp::Right, Box::new(x.clone()), 32), &vars).unwrap(),
        "0u"
    );
    let cmp = bin(BinOp::Lt, x.clone(), y.clone());
    let dbl_not = Expr::Not(Box::new(Expr::Not(Box::new(cmp.clone()))));
    assert_eq!(expr_c(&dbl_not, &vars).unwrap(), "(uint32_t)(v[0] < v[1])");
    let dbl_eq0 = bin(BinOp::Eq, bin(BinOp::Eq, cmp, Expr::Lit(0)), Expr::Lit(0));
    assert_eq!(expr_c(&dbl_eq0, &vars).unwrap(), "(uint32_t)(v[0] < v[1])");
    let trapping = bin(BinOp::And, bin(BinOp::Div, x.clone(), y), Expr::Lit(0));
    assert_eq!(
        expr_c(&trapping, &vars).unwrap(),
        "(rc_div(v[0], v[1]) & 0u)"
    );
    let biased_sar = bin(
        BinOp::Sub,
        Expr::Shift(
            ShiftOp::Right,
            Box::new(bin(BinOp::Xor, x.clone(), Expr::Lit(wide_forms::SIGN))),
            31,
        ),
        Expr::Lit(1),
    );
    assert_eq!(expr_c(&biased_sar, &vars).unwrap(), "rc_sar(v[0], 31u)");
    let ext = crate::wide_lift::pair_with(&x, &biased_sar, &vars, &crate::scratch::Locals::none())
        .expect("sign_ext");
    assert!(ext.gain);
    assert_eq!(ext.c, "(uint64_t)(int64_t)(int32_t)v[0]");
}

#[test]
fn large_contiguous_zero_check_emits_loop_and_mem_xor_undo_pairs() {
    let mut blocks = Vec::new();
    let n = 66u32;
    let mut next_val = n;
    let mut next_lbl = 0u32;
    let mut prev_vals: Vec<u32> = (0..n).collect();
    let mut prev_head = Link::Ends(vals(&prev_vals));
    for w in 0..64usize {
        let lt = next_lbl;
        let le = next_lbl + 1;
        let jt = next_lbl + 2;
        let je = next_lbl + 3;
        next_lbl += 4;
        let t_in: Vec<u32> = (next_val..next_val + n).collect();
        next_val += n;
        let e_in: Vec<u32> = (next_val..next_val + n).collect();
        next_val += n;
        let j_in: Vec<u32> = (next_val..next_val + n).collect();
        next_val += n;
        blocks.push(Arc::new(Block {
            head: prev_head,
            body: Vec::new(),
            tail: if_fork(Expr::Lit(1), lt, le, &prev_vals),
        }));
        blocks.push(Arc::new(Block {
            head: Link::Jump(Label(lt), vals(&t_in)),
            body: Vec::new(),
            tail: Link::Jump(Label(jt), vals(&t_in)),
        }));
        blocks.push(Arc::new(Block {
            head: Link::Jump(Label(le), vals(&e_in)),
            body: Vec::new(),
            tail: Link::Jump(Label(je), vals(&e_in)),
        }));
        prev_head = if_fork(Expr::Not(Box::new(Expr::Val(v(j_in[w])))), jt, je, &j_in);
        prev_vals = j_in;
    }
    let m1 = next_val;
    let acc1 = next_val + 1;
    let m2 = next_val + 2;
    let mut end_vals = prev_vals.clone();
    end_vals[64] = m2;
    end_vals[65] = acc1;
    blocks.push(Arc::new(Block {
        head: prev_head,
        body: vec![
            Instr::Mem {
                op: MemOp::Xor,
                dst: v(m1),
                src: v(prev_vals[64]),
                addr: Expr::Lit(0),
            },
            upd(UpdateOp::Add, acc1, prev_vals[65], Expr::Val(v(m1))),
            Instr::Mem {
                op: MemOp::Xor,
                dst: v(m2),
                src: v(m1),
                addr: Expr::Lit(0),
            },
        ],
        tail: Link::Ends(vals(&end_vals)),
    }));
    let main = Proc {
        borrowed: Vec::new(),
        name: "main".into(),
        blocks,
    };
    let m = Module {
        vars: (0..n).map(|k| format!("v{k}")).collect(),
        procs: Vec::new(),
        main,
    };
    let c = emit(&m, 4).expect("emits");
    let main_f = fn_slice(&c, "rc_main_f");
    assert!(
        main_f.contains("for (size_t rc_i = 0u; rc_i < 64u; rc_i++) rc_z |= v[0u + rc_i];"),
        "{main_f}"
    );
    assert!(main_f.contains("const uint32_t rc_o0 = v[64];"), "{main_f}");
    assert!(main_f.contains("v[64] = rc_o0;"), "{main_f}");
}

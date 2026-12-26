use crate::footprint::Facts;
use crate::shape::{Node, tree};
use crate::undo::pairs;
use crate::vars::Vars;
use crate::wide_fuse::fuse;
use crate::zero::run as zero_run;
use crate::{Key, MAIN, emit, recursive_set};
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, Instr, Link, MemOp, Module, Proc, UpdateOp, Value, Values,
};
use std::collections::BTreeMap;
use std::sync::Arc;

fn v(n: u32) -> Value {
    Value(n)
}

fn vals(vs: &[u32]) -> Values {
    vs.iter().copied().map(Value).collect()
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

fn call_instr(dir: Dir, proc: usize, args: &[u32], results: &[u32]) -> Instr {
    Instr::Call {
        dir,
        proc,
        args: vals(args),
        results: vals(results),
    }
}

#[test]
fn bug1_main_c_guards_rc_m_pointer_arithmetic_and_novars_emits_cleanly() {
    let m = Module {
        vars: Vec::new(),
        procs: Vec::new(),
        main: proc_one("main", Values::new(), Vec::new(), Values::new()),
    };
    let c = emit(&m, 0).expect("novars module emits");
    let hdr = concat!(
        "#define RC_NVARS ((size_t)0)\n",
        "#define RC_MEMORY 0\n",
        "#define RC_MSIZE ((size_t)0)\n"
    );
    assert!(c.contains(hdr));
    assert!(c.contains("rc_m = n > rc_vars ? w + rc_vars : NULL;"));
    assert!(!c.contains("rc_m = w + rc_vars;"));
    let main_f = "static RC_UNUSED void rc_main_f(uint32_t *restrict v)\n{\n    (void)v;\n}\n\n";
    let main_b = "static RC_UNUSED void rc_main_b(uint32_t *restrict v)\n{\n    (void)v;\n}\n\n";
    assert!(c.contains(main_f));
    assert!(c.contains(main_b));
}

#[test]
fn bug2_main_c_checks_ferror_in_rc_text() {
    let start = MAIN.find("static char *rc_text(").expect("rc_text");
    let end = start + MAIN[start..].find("\n}\n").expect("rc_text end");
    let body = &MAIN[start..end];
    let ferror_pos = body.find("if (ferror(f))").expect("ferror check");
    let fclose_pos = body.find("fclose(f)").expect("fclose");
    assert!(ferror_pos < fclose_pos);
    let guarded = &body[ferror_pos..fclose_pos];
    assert!(guarded.contains("free(text);"));
    assert!(guarded.contains("text = NULL;"));
}

#[test]
fn recursive_set_tarjan_scc_matches_cycle_reachability() {
    let k0: Key = (None, false);
    let k1: Key = (Some(0), false);
    let k2: Key = (Some(1), false);
    let k3: Key = (Some(2), false);
    let k4: Key = (Some(3), false);
    let k5: Key = (Some(4), false);
    let k6: Key = (Some(5), false);
    let k7: Key = (Some(6), false);
    let graph = BTreeMap::from([
        (k0, vec![k1, k3]),
        (k1, vec![k2]),
        (k2, vec![k1]),
        (k3, vec![k4, k5]),
        (k4, vec![k6]),
        (k5, vec![k6]),
        (k6, vec![]),
        (k7, vec![k7]),
    ]);
    let keys: Vec<Key> = graph.keys().copied().collect();
    assert_eq!(
        recursive_set(&keys, &graph),
        vec![false, true, true, false, false, false, false, true]
    );
}

#[test]
fn undo_pairs_prefilter_nested_and_available_invalidation() {
    let base_mod = Module {
        vars: vec!["a".into(), "b".into(), "c".into()],
        procs: Vec::new(),
        main: proc_one("main", vals(&[0, 1, 2]), Vec::new(), vals(&[0, 1, 2])),
    };
    let (facts, _) = Facts::of(&base_mod, 0).expect("facts");

    let unmatched = proc_one(
        "unmatched",
        vals(&[0, 1, 2]),
        vec![
            upd(UpdateOp::Add, 3, 0, Expr::Lit(1)),
            upd(UpdateOp::Xor, 4, 1, Expr::Lit(2)),
            upd(UpdateOp::Add, 5, 2, Expr::Lit(3)),
        ],
        vals(&[3, 4, 5]),
    );
    let vars = Vars::of(&unmatched, 3).expect("vars");
    let ns = tree(&unmatched).expect("tree");
    assert!(pairs(&facts, &vars, &ns).expect("pairs").is_empty());
    assert!(pairs(&facts, &vars, &ns[..1]).expect("single").is_empty());

    let nested = proc_one(
        "nested",
        vals(&[0, 1, 2]),
        vec![
            upd(UpdateOp::Add, 3, 0, Expr::Lit(5)),
            upd(UpdateOp::Xor, 4, 1, Expr::Lit(7)),
            upd(UpdateOp::Xor, 5, 4, Expr::Lit(7)),
            upd(UpdateOp::Add, 6, 2, Expr::Lit(9)),
            upd(UpdateOp::Sub, 7, 3, Expr::Lit(5)),
        ],
        vals(&[7, 5, 6]),
    );
    let vars = Vars::of(&nested, 3).expect("vars");
    let ns = tree(&nested).expect("tree");
    let ps = pairs(&facts, &vars, &ns).expect("nested pairs");
    assert_eq!(ps.len(), 2);
    assert_eq!((ps[0].at, ps[0].end), (1, 2));
    assert_eq!(ps[0].vars, vec![1]);
    assert_eq!((ps[1].at, ps[1].end), (0, 4));
    assert_eq!(ps[1].vars, vec![0]);

    let overlapped = proc_one(
        "overlapped",
        vals(&[0, 1, 2]),
        vec![
            upd(UpdateOp::Xor, 3, 1, Expr::Lit(7)),
            upd(UpdateOp::Add, 4, 0, Expr::Lit(5)),
            upd(UpdateOp::Xor, 5, 3, Expr::Lit(7)),
            upd(UpdateOp::Sub, 6, 4, Expr::Lit(5)),
        ],
        vals(&[6, 5, 2]),
    );
    let vars = Vars::of(&overlapped, 3).expect("vars");
    let ns = tree(&overlapped).expect("tree");
    let ps = pairs(&facts, &vars, &ns).expect("overlapped pairs");
    assert_eq!(ps.len(), 1);
    assert_eq!((ps[0].at, ps[0].end), (1, 3));
    assert_eq!(ps[0].vars, vec![0]);

    let nested_outer = proc_one(
        "nested_outer",
        vals(&[0, 1, 2]),
        vec![
            upd(UpdateOp::Xor, 3, 1, Expr::Lit(7)),
            upd(UpdateOp::Add, 4, 3, Expr::Lit(5)),
            upd(UpdateOp::Xor, 5, 4, Expr::Lit(7)),
            upd(UpdateOp::Xor, 6, 5, Expr::Lit(7)),
            upd(UpdateOp::Sub, 7, 6, Expr::Lit(5)),
            upd(UpdateOp::Xor, 8, 7, Expr::Lit(7)),
        ],
        vals(&[0, 8, 2]),
    );
    let vars = Vars::of(&nested_outer, 3).expect("vars");
    let ns = tree(&nested_outer).expect("tree");
    let ps = pairs(&facts, &vars, &ns).expect("nested outer pairs");
    assert_eq!(ps.len(), 3);
    assert_eq!((ps[0].at, ps[0].end), (2, 3));
    assert_eq!((ps[1].at, ps[1].end), (1, 4));
    assert_eq!((ps[2].at, ps[2].end), (0, 5));
}

#[test]
fn zero_run_respects_undo_boundaries() {
    let p = proc_one("z", vals(&[0, 1, 2]), Vec::new(), vals(&[0, 1, 2]));
    let vars = Vars::of(&p, 3).expect("vars");
    let one = Expr::Lit(1);
    let z0 = Expr::Not(Box::new(Expr::Val(v(0))));
    let z1 = Expr::Not(Box::new(Expr::Val(v(1))));
    let z2 = Expr::Not(Box::new(Expr::Val(v(2))));
    let noop = upd(UpdateOp::Xor, 3, 0, Expr::Lit(0));
    let ns = vec![
        Node::If {
            cond: &one,
            then: Vec::new(),
            els: Vec::new(),
            join: &z0,
        },
        Node::Instr(&noop),
        Node::If {
            cond: &one,
            then: Vec::new(),
            els: Vec::new(),
            join: &z1,
        },
        Node::If {
            cond: &one,
            then: Vec::new(),
            els: Vec::new(),
            join: &z2,
        },
    ];
    assert_eq!(
        zero_run(&ns, &[], &[], &vars).expect("zero run"),
        Some((4, vec![0, 1, 2]))
    );
    assert_eq!(
        zero_run(&ns, &[], &[false, false, false, true], &vars).expect("bounded"),
        Some((3, vec![0, 1]))
    );
    assert_eq!(
        zero_run(&ns, &[], &[false, false, true, false], &vars).expect("single"),
        None
    );
}

#[test]
fn wide_fuse_carry_and_xor_pair() {
    let p = proc_one("w", vals(&[0, 1, 2, 3]), Vec::new(), vals(&[0, 1, 2, 3]));
    let vars = Vars::of(&p, 4).expect("vars");
    let i0 = upd(UpdateOp::Add, 4, 0, Expr::Val(v(2)));
    let carry = bin(BinOp::Lt, Expr::Val(v(4)), Expr::Val(v(2)));
    let i1 = upd(UpdateOp::Add, 5, 1, bin(BinOp::Add, Expr::Val(v(3)), carry));
    let want_add = concat!(
        "{ const uint64_t rc_x = rc_get64(v + 0) + rc_get64(v + 2); ",
        "rc_put64(v + 0, rc_x); }"
    );
    assert_eq!(
        fuse(&[&i0, &i1], &vars).expect("carry pair"),
        Some((2, want_add.into()))
    );

    let x0 = upd(UpdateOp::Xor, 4, 0, Expr::Val(v(2)));
    let x1 = upd(UpdateOp::Xor, 5, 1, Expr::Val(v(3)));
    let want_xor = concat!(
        "{ const uint64_t rc_x = rc_get64(v + 0) ^ rc_get64(v + 2); ",
        "rc_put64(v + 0, rc_x); }"
    );
    assert_eq!(
        fuse(&[&x0, &x1], &vars).expect("xor pair"),
        Some((2, want_xor.into()))
    );
}

#[test]
fn footprint_dedup_mutual_recursion_and_work_bound() {
    let p0 = proc_one(
        "p0",
        vals(&[0, 1]),
        vec![
            upd(UpdateOp::Add, 2, 0, Expr::Lit(1)),
            call_instr(Dir::Forward, 1, &[2, 1], &[3, 4]),
            call_instr(Dir::Forward, 1, &[3, 4], &[5, 6]),
        ],
        vals(&[5, 6]),
    );
    let p1 = proc_one(
        "p1",
        vals(&[0, 1]),
        vec![
            upd(UpdateOp::Add, 2, 1, Expr::Lit(2)),
            call_instr(Dir::Forward, 0, &[0, 2], &[3, 4]),
        ],
        vals(&[3, 4]),
    );
    let main = proc_one(
        "main",
        vals(&[0, 1]),
        vec![call_instr(Dir::Forward, 0, &[0, 1], &[2, 3])],
        vals(&[2, 3]),
    );
    let m = Module {
        vars: vec!["x".into(), "y".into()],
        procs: vec![p0, p1],
        main,
    };
    let (facts, cache) = Facts::of(&m, 0).expect("facts");
    assert_eq!(
        facts.get(0).writes.iter().copied().collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(
        facts.get(1).writes.iter().copied().collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert!(cache[0].is_some() && cache[1].is_some());
    assert_eq!(facts.work, vec![7, 2]);
}

#[test]
fn emit_golden_c99_parity_for_undo_inline_and_memory() {
    let p0 = proc_one(
        "p0",
        vals(&[0, 1, 2]),
        vec![
            upd(UpdateOp::Add, 3, 0, Expr::Lit(7)),
            upd(UpdateOp::Xor, 4, 1, Expr::Val(v(3))),
        ],
        vals(&[3, 4, 2]),
    );
    let main = proc_one(
        "main",
        vals(&[0, 1, 2]),
        vec![
            call_instr(Dir::Forward, 0, &[0, 1, 2], &[3, 4, 5]),
            upd(UpdateOp::Add, 6, 5, Expr::Val(v(4))),
            call_instr(Dir::Backward, 0, &[3, 4, 6], &[7, 8, 9]),
            Instr::Mem {
                op: MemOp::Exch,
                dst: v(10),
                src: v(9),
                addr: Expr::Lit(1),
            },
        ],
        vals(&[7, 8, 10]),
    );
    let m = Module {
        vars: vec!["x".into(), "y".into(), "z".into()],
        procs: vec![p0],
        main,
    };
    let c = emit(&m, 4).expect("emit");
    let exch = concat!(
        "    { const uint32_t rc_a = 1u; ",
        "const uint32_t rc_w = m[rc_a]; ",
        "m[rc_a] = v[2]; v[2] = rc_w; }"
    );
    let want_decls = format!(
        "\
#define RC_NVARS ((size_t)3)
#define RC_MEMORY 1
#define RC_MSIZE ((size_t)4)

static RC_UNUSED void rc_main_f(uint32_t *restrict v);
static RC_UNUSED void rc_main_b(uint32_t *restrict v);
static RC_INLINE void rc_p0_f(uint32_t *restrict v);
static RC_INLINE void rc_p0_b(uint32_t *restrict v);

static RC_UNUSED void rc_main_f(uint32_t *restrict v)
{{
    (void)v;
    uint32_t *restrict m = rc_m;
    const uint32_t rc_s0[2] = {{ v[0], v[1] }};
    rc_p0_f(v);
    v[2] += v[1];
    v[0] = rc_s0[0];
    v[1] = rc_s0[1];
{exch}
}}

static RC_UNUSED void rc_main_b(uint32_t *restrict v)
{{
    (void)v;
    uint32_t *restrict m = rc_m;
{exch}
    const uint32_t rc_s0[2] = {{ v[0], v[1] }};
    rc_p0_f(v);
    v[2] -= v[1];
    v[0] = rc_s0[0];
    v[1] = rc_s0[1];
}}

static RC_INLINE void rc_p0_f(uint32_t *restrict v)
{{
    (void)v;
    v[0] += 7u;
    v[1] ^= v[0];
}}

static RC_INLINE void rc_p0_b(uint32_t *restrict v)
{{
    (void)v;
    v[1] ^= v[0];
    v[0] -= 7u;
}}
"
    );
    assert!(c.contains(&want_decls), "unexpected C99:\n{c}");
}

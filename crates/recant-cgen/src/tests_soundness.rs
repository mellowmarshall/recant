use crate::bounds::Bounds;
use crate::emit;
use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms;
use crate::wide_fuse::mul128_pair;
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, Fork, Instr, Label, Lane, Link, MemOp, Module, Proc, Region, UpdateOp,
    Value, Values, WideOp,
};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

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

fn fork(region: Region, cond: Expr, t: u32, e: u32, vs: &[u32]) -> Link {
    Link::Fork(Fork {
        region,
        cond,
        labels: [Label(t), Label(e)],
        values: vals(vs),
    })
}

pub(super) fn compile_strict(
    tag: &str,
    c_src: &str,
    extra: &[&str],
) -> (std::path::PathBuf, std::path::PathBuf) {
    let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("recant-cgen-s-{tag}-{}-{n}", std::process::id()));
    let c_path = base.with_extension("c");
    let bin_path = base.with_extension("bin");
    std::fs::write(&c_path, c_src).expect("write c");
    let out = Command::new("cc")
        .args([
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
            "-O2",
        ])
        .args(extra)
        .arg(&c_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("run cc");
    assert!(
        out.status.success(),
        "cc failed for {tag} {extra:?}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (c_path, bin_path)
}

struct Builder {
    n: u32,
    blocks: Vec<Arc<Block>>,
    head: Link,
    cur: Vec<u32>,
    next_val: u32,
    next_lbl: u32,
}

impl Builder {
    fn new(n: u32) -> Builder {
        let cur: Vec<u32> = (0..n).collect();
        Builder {
            n,
            blocks: Vec::new(),
            head: Link::Ends(vals(&cur)),
            cur,
            next_val: n,
            next_lbl: 0,
        }
    }

    fn fresh_vec(&mut self) -> Vec<u32> {
        let out: Vec<u32> = (self.next_val..self.next_val + self.n).collect();
        self.next_val += self.n;
        out
    }

    fn fresh_val(&mut self) -> u32 {
        let x = self.next_val;
        self.next_val += 1;
        x
    }

    fn fresh_lbl(&mut self) -> u32 {
        let l = self.next_lbl;
        self.next_lbl += 1;
        l
    }

    fn empty_assert(&mut self, mk_join: impl FnOnce(&[u32]) -> Expr) {
        let (lt, le, jt, je) = (
            self.fresh_lbl(),
            self.fresh_lbl(),
            self.fresh_lbl(),
            self.fresh_lbl(),
        );
        let (t_in, e_in, j_in) = (self.fresh_vec(), self.fresh_vec(), self.fresh_vec());
        let head = std::mem::replace(
            &mut self.head,
            fork(Region::If, mk_join(&j_in), jt, je, &j_in),
        );
        self.blocks.push(Arc::new(Block {
            head,
            body: Vec::new(),
            tail: fork(Region::If, Expr::Lit(1), lt, le, &self.cur),
        }));
        self.blocks.push(Arc::new(Block {
            head: Link::Jump(Label(lt), vals(&t_in)),
            body: Vec::new(),
            tail: Link::Jump(Label(jt), vals(&t_in)),
        }));
        self.blocks.push(Arc::new(Block {
            head: Link::Jump(Label(le), vals(&e_in)),
            body: Vec::new(),
            tail: Link::Jump(Label(je), vals(&e_in)),
        }));
        self.cur = j_in;
    }

    fn zero_check(&mut self, var: usize) {
        self.empty_assert(|j| Expr::Not(Box::new(Expr::Val(v(j[var])))));
    }

    fn segment(&mut self, body: Vec<Instr>, out: Vec<u32>) {
        let lbl = self.fresh_lbl();
        let head = std::mem::replace(&mut self.head, Link::Ends(Values::new()));
        self.blocks.push(Arc::new(Block {
            head,
            body,
            tail: Link::Jump(Label(lbl), vals(&out)),
        }));
        let next = self.fresh_vec();
        self.head = Link::Jump(Label(lbl), vals(&next));
        self.cur = next;
    }

    fn counted_loop(&mut self, idx: usize, hi: u32, emit_body: impl FnOnce(&mut Builder)) {
        let (l_top, l_back, l_exit, l_ret) = (
            self.fresh_lbl(),
            self.fresh_lbl(),
            self.fresh_lbl(),
            self.fresh_lbl(),
        );
        let head = std::mem::replace(&mut self.head, Link::Ends(Values::new()));
        self.blocks.push(Arc::new(Block {
            head,
            body: Vec::new(),
            tail: Link::Jump(Label(l_top), vals(&self.cur)),
        }));
        let top_in = self.fresh_vec();
        self.head = fork(
            Region::Loop,
            bin(BinOp::Eq, Expr::Val(v(top_in[idx])), Expr::Lit(0)),
            l_top,
            l_back,
            &top_in,
        );
        self.cur = top_in;
        emit_body(self);
        let h = std::mem::replace(&mut self.head, Link::Ends(Values::new()));
        self.blocks.push(Arc::new(Block {
            head: h,
            body: Vec::new(),
            tail: fork(
                Region::Loop,
                bin(BinOp::Eq, Expr::Val(v(self.cur[idx])), Expr::Lit(hi)),
                l_exit,
                l_ret,
                &self.cur,
            ),
        }));
        let ret_in = self.fresh_vec();
        let idx1 = self.fresh_val();
        let mut ret_out = ret_in.clone();
        ret_out[idx] = idx1;
        self.blocks.push(Arc::new(Block {
            head: Link::Jump(Label(l_ret), vals(&ret_in)),
            body: vec![upd(UpdateOp::Add, idx1, ret_in[idx], Expr::Lit(1))],
            tail: Link::Jump(Label(l_back), vals(&ret_out)),
        }));
        let exit_in = self.fresh_vec();
        let idx_clr = self.fresh_val();
        let mut after_clr = exit_in.clone();
        after_clr[idx] = idx_clr;
        let l_after = self.fresh_lbl();
        self.blocks.push(Arc::new(Block {
            head: Link::Jump(Label(l_exit), vals(&exit_in)),
            body: vec![upd(UpdateOp::Xor, idx_clr, exit_in[idx], Expr::Lit(hi))],
            tail: Link::Jump(Label(l_after), vals(&after_clr)),
        }));
        let cont_in = self.fresh_vec();
        self.head = Link::Jump(Label(l_after), vals(&cont_in));
        self.cur = cont_in;
    }

    fn memzero_loop(&mut self, idx: usize, tmp: usize, hi: u32) {
        self.counted_loop(idx, hi, |b| {
            let tmp1 = b.fresh_val();
            let mut after = b.cur.clone();
            after[tmp] = tmp1;
            let instr = Instr::Mem {
                op: MemOp::Xor,
                dst: v(tmp1),
                src: v(b.cur[tmp]),
                addr: Expr::Val(v(b.cur[idx])),
            };
            b.segment(vec![instr], after);
            b.zero_check(tmp);
        });
    }

    fn finish(mut self, name: &str) -> Proc {
        self.blocks.push(Arc::new(Block {
            head: self.head,
            body: Vec::new(),
            tail: Link::Ends(vals(&self.cur)),
        }));
        Proc {
            borrowed: Vec::new(),
            name: name.into(),
            blocks: self.blocks,
        }
    }
}

fn looping_mem_writer(hi: u32) -> Proc {
    let mut b = Builder::new(5);
    b.counted_loop(0, hi, |b| {
        b.empty_assert(|j| bin(BinOp::Lt, Expr::Val(v(j[0])), Expr::Lit(hi + 1)));
        let (t1, t2, t3) = (b.fresh_val(), b.fresh_val(), b.fresh_val());
        let mut after = b.cur.clone();
        after[1] = t3;
        let body = vec![
            Instr::Mem {
                op: MemOp::Exch,
                dst: v(t1),
                src: v(b.cur[1]),
                addr: Expr::Val(v(b.cur[0])),
            },
            upd(UpdateOp::Xor, t2, t1, Expr::Val(v(b.cur[2]))),
            Instr::Mem {
                op: MemOp::Exch,
                dst: v(t3),
                src: v(t2),
                addr: Expr::Val(v(b.cur[0])),
            },
        ];
        b.segment(body, after);
        b.empty_assert(|j| bin(BinOp::Lt, Expr::Val(v(j[0])), Expr::Lit(hi + 1)));
    });
    b.finish("writer")
}

fn checked_zero_mem_module(post_check: bool) -> Module {
    let mut b = Builder::new(5);
    b.zero_check(3);
    b.zero_check(4);
    b.memzero_loop(3, 4, 63);
    let c1 = b.fresh_vec();
    let f1 = b.fresh_val();
    let mut after_mut = c1.clone();
    after_mut[2] = f1;
    let call_fwd = vec![
        Instr::Call {
            dir: Dir::Forward,
            proc: 0,
            args: vals(&b.cur),
            results: vals(&c1),
        },
        upd(UpdateOp::Xor, f1, c1[2], Expr::Lit(1)),
    ];
    b.segment(call_fwd, after_mut);
    if post_check {
        b.memzero_loop(3, 4, 63);
    }
    let c2 = b.fresh_vec();
    let call_bwd = vec![Instr::Call {
        dir: Dir::Backward,
        proc: 0,
        args: vals(&b.cur),
        results: vals(&c2),
    }];
    b.segment(call_bwd, c2);
    if post_check {
        b.memzero_loop(3, 4, 63);
    }
    Module {
        vars: vec![
            "i".into(),
            "tmp".into(),
            "flag".into(),
            "ci".into(),
            "ctmp".into(),
        ],
        procs: vec![looping_mem_writer(63)],
        main: b.finish("main"),
    }
}

#[test]
fn checked_zero_mem_restore_invalidates_stale_guaranteed_and_compiles_strict() {
    let m_guard = checked_zero_mem_module(true);
    let c_guard = emit(&m_guard, 64).expect("emits guarded");
    assert!(c_guard.contains("RC_UNUSED int rc_mz0 = 0;"), "{c_guard}");
    assert!(c_guard.contains("if (!rc_mz0) {"), "{c_guard}");
    let (c1, bin1) = compile_strict("p0_guard", &c_guard, &[]);
    let out = Command::new(&bin1)
        .args(["--store", "0,0,0,0,0"])
        .output()
        .expect("run p0_guard");
    let _ = std::fs::remove_file(&c1);
    let _ = std::fs::remove_file(&bin1);
    assert_eq!(out.status.code(), Some(3), "must trap SAssert: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "stop SAssert");

    let m_unused = checked_zero_mem_module(false);
    let c_unused = emit(&m_unused, 64).expect("emits unused guard");
    assert!(c_unused.contains("RC_UNUSED int rc_mz0 = 0;"), "{c_unused}");
    assert!(c_unused.contains("(void)rc_mz0;"), "{c_unused}");
    for extra in [&[][..], &["-DRECANT_UNCHECKED"][..]] {
        let (c2, bin2) = compile_strict("p1_unused_mz", &c_unused, extra);
        let _ = std::fs::remove_file(&c2);
        let _ = std::fs::remove_file(&bin2);
    }
}

#[test]
fn scratch_promotion_skips_unreferenced_entry_zero_vars_and_compiles_strict() {
    let mut b = Builder::new(19);
    for w in 1..19usize {
        b.zero_check(w);
    }
    let mut body = Vec::new();
    let mut cur = b.cur.clone();
    for w in 1..18usize {
        let d = b.fresh_val();
        body.push(upd(UpdateOp::Xor, d, cur[w], Expr::Val(v(cur[0]))));
        cur[w] = d;
    }
    for w in (1..18usize).rev() {
        let d = b.fresh_val();
        body.push(upd(UpdateOp::Xor, d, cur[w], Expr::Val(v(cur[0]))));
        cur[w] = d;
    }
    b.segment(body, cur);
    for w in 1..19usize {
        b.zero_check(w);
    }
    let m = Module {
        vars: (0..19).map(|k| format!("v{k}")).collect(),
        procs: Vec::new(),
        main: b.finish("main"),
    };
    let c = emit(&m, 0).expect("emits");
    assert!(c.contains("rc_l1 = 0u"), "{c}");
    assert!(
        !c.contains("rc_l18"),
        "unreferenced var must not promote: {c}"
    );
    let (cp, bp) = compile_strict("p1_scratch_unused", &c, &[]);
    let _ = std::fs::remove_file(&cp);
    let _ = std::fs::remove_file(&bp);
}

#[test]
fn mul128_binds_temporaries_for_locals_and_bounds_rejects_vacuous_lt_zero() {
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
        upd(UpdateOp::Xor, 8, 4, mul_lo),
        upd(UpdateOp::Xor, 9, 5, mul_hi),
        upd(UpdateOp::Xor, 10, 6, slo),
        upd(UpdateOp::Xor, 11, 7, shi),
    ];
    let p = Proc {
        borrowed: Vec::new(),
        name: "m".into(),
        blocks: vec![Arc::new(Block {
            head: Link::Ends(vals(&[0, 1, 2, 3, 4, 5, 6, 7])),
            body: body.clone(),
            tail: Link::Ends(vals(&[0, 1, 2, 3, 8, 9, 10, 11])),
        })],
    };
    let vars = Vars::of(&p, 8).expect("vars");
    let locals = Locals::from_slice(&[4, 5, 6, 7]);
    let c = mul128_pair([&body[0], &body[1], &body[2], &body[3]], &vars, &locals)
        .expect("ok")
        .expect("fuses");
    assert!(
        c.contains(
            "const uint64_t rc_x0 = rc_w64(rc_l4, rc_l5) ^ rc_lo, rc_x1 = rc_w64(rc_l6, rc_l7) ^ rc_hi;"
        ),
        "{c}"
    );
    assert!(
        c.contains("rc_l4 = (uint32_t)(rc_x0); rc_l5 = (uint32_t)((rc_x0) >> 32);"),
        "{c}"
    );
    assert_eq!(c.matches("rc_w64(rc_l4, rc_l5)").count(), 1, "{c}");

    let mut bounds = Bounds::new();
    let lt_zero = bin(BinOp::Lt, Expr::Val(v(0)), Expr::Lit(0));
    bounds
        .record(
            &lt_zero,
            "(uint32_t)(v[0] < 0u)".into(),
            &vars,
            &Locals::none(),
        )
        .expect("record");
    assert!(
        !bounds
            .in_bounds(&Expr::Val(v(0)), &vars, &Locals::none(), 0)
            .expect("check")
    );
}

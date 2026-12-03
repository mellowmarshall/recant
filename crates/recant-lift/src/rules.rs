//! The lifter's instruction rules, stated once as data (#178): each rule
//! names an LLVM instruction form, the R-MIR expression it computes into
//! its value's fresh ancilla (`crate::ops`, or the restoring division of
//! `crate::divide`), and the preconditions it needs. The lifter's emission
//! reads this table ([`of`], [`rule`]); recant-smt's structural lift check
//! reads it too (`lift_rules`, `lift_struct`): it matches each instruction
//! of its own LLVM reading to a rule here, builds the rule's expression on
//! the instruction's operands, and proves each real instance once against
//! that reading.
//!
//! Flags (`nuw nsw exact disjoint nneg samesign`), `range` attributes and
//! `llvm.abs`'s `is_int_min_poison` only add poison; no rule reads them,
//! and each lemma states its instance with them (the word the rule gives is
//! the reading's bits, poison or not).

use crate::llvm::{Bin, Div, Inst, Intrinsic, Op, Pred};
use crate::ops::{self, Arg};
use crate::walk::{stmt, update};
use recant_syntax::ast::{BinOp, Expr, ShiftOp, Stmt, StmtKind, UpdateOp};

/// A precondition a rule's lemma assumes: each is undefined behaviour in
/// LLVM when it fails, and stated by name, never hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pre {
    /// The divisor (operand 1) is neither 0 nor poison (LLVM: both are
    /// undefined behaviour).
    DivisorNonzero,
}

/// How a rule computes its value.
#[derive(Clone, Copy, Debug)]
pub enum Form {
    /// One expression at width `w` (operands of width `aw`).
    Expr(fn(w: u32, aw: u32, args: &[Arg]) -> Expr),
    /// A restoring division (`crate::divide`): steps into the scratch
    /// ancillas, the copy of the result, the steps undone.
    Divide(Div),
    /// A shift (`shl`, `lshr` or `ashr`): one expression (`ops::shifted`:
    /// by a value, the sum over every amount), the form of a loop lifted in
    /// place; outside those loops a shift by a value is [`shift_steps`]
    /// into the value's ancilla and an ancilla of its own.
    Shift(Bin),
    /// A funnel shift (`llvm.fshl` or `llvm.fshr`, #608): one expression
    /// (`ops::funnel`: by a value, the sum over every amount), the form of
    /// a loop lifted in place; outside those loops a funnel shift by a
    /// value is [`funnel_steps`] into the value's ancilla and an ancilla
    /// of its own (`straight` takes 32-bit rotations `a == b` in place).
    Funnel(Intrinsic),
    /// `llvm.ctlz.i32(..., i1 false)` (#640): one expression (`ops::ctlz`),
    /// the form of a loop lifted in place or a constant operand; outside
    /// those loops a non-constant `ctlz` is [`ctlz_steps`] (5-stage binary
    /// search into 4 stage ancillas and the value's ancilla).
    Ctlz,
    /// A load at a run-time index (`crate::memory`): `v ^= m[base + x]`
    /// (MXOR) into the value's fresh ancilla, `base` the array's first
    /// data word.
    Load,
    /// A store at a run-time index (#387, `crate::store`): an exchange into
    /// a history word, no expression.
    Store,
    /// A call of a pure scalar function of the module (#1026,
    /// `crate::scall`): the arguments copied into the callee's inputs,
    /// `call`, the result copied out, `uncall`, the inputs cleared.
    Call,
}

/// One rule.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Its name: the LLVM opcode, `icmp.<pred>`, or the intrinsic.
    pub name: &'static str,
    /// What it computes.
    pub form: Form,
    /// Its preconditions.
    pub pre: &'static [Pre],
}

const fn ex(name: &'static str, f: fn(u32, u32, &[Arg]) -> Expr) -> Rule {
    Rule {
        name,
        form: Form::Expr(f),
        pre: &[],
    }
}

const fn sh(name: &'static str, op: Bin) -> Rule {
    Rule {
        name,
        form: Form::Shift(op),
        pre: &[],
    }
}

fn a(args: &[Arg], i: usize) -> Arg {
    args.get(i).cloned().unwrap_or(Arg {
        e: ops::lit(0),
        k: Some(0),
    })
}

fn bin(op: BinOp) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |w, _, x| ops::word(op, w, &a(x, 0), &a(x, 1))
}

fn cmp(p: Pred) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |_, aw, x| ops::icmp(p, aw, &a(x, 0), &a(x, 1))
}

fn call(f: Intrinsic) -> impl Fn(u32, u32, &[Arg]) -> Expr {
    move |w, _, x| ops::intrinsic(f, w, x)
}

/// The table.
pub const RULES: &[Rule] = &[
    ex("add", |w, aw, x| bin(BinOp::Add)(w, aw, x)),
    ex("sub", |w, aw, x| bin(BinOp::Sub)(w, aw, x)),
    ex("mul", |w, aw, x| bin(BinOp::Mul)(w, aw, x)),
    ex("xor", |w, aw, x| bin(BinOp::Xor)(w, aw, x)),
    ex("and", |w, aw, x| bin(BinOp::And)(w, aw, x)),
    ex("or", |w, aw, x| bin(BinOp::Or)(w, aw, x)),
    sh("shl", Bin::Shl),
    sh("lshr", Bin::Lshr),
    sh("ashr", Bin::Ashr),
    ex("icmp.eq", |w, aw, x| cmp(Pred::Eq)(w, aw, x)),
    ex("icmp.ne", |w, aw, x| cmp(Pred::Ne)(w, aw, x)),
    ex("icmp.ugt", |w, aw, x| cmp(Pred::Ugt)(w, aw, x)),
    ex("icmp.uge", |w, aw, x| cmp(Pred::Uge)(w, aw, x)),
    ex("icmp.ult", |w, aw, x| cmp(Pred::Ult)(w, aw, x)),
    ex("icmp.ule", |w, aw, x| cmp(Pred::Ule)(w, aw, x)),
    ex("icmp.sgt", |w, aw, x| cmp(Pred::Sgt)(w, aw, x)),
    ex("icmp.sge", |w, aw, x| cmp(Pred::Sge)(w, aw, x)),
    ex("icmp.slt", |w, aw, x| cmp(Pred::Slt)(w, aw, x)),
    ex("icmp.sle", |w, aw, x| cmp(Pred::Sle)(w, aw, x)),
    ex("select", |_, _, x| {
        ops::select_args(&a(x, 0), &a(x, 1), &a(x, 2))
    }),
    ex("zext", |_, _, x| a(x, 0).e),
    ex("freeze", |_, _, x| a(x, 0).e),
    ex("sext", |w, aw, x| ops::sext_arg(&a(x, 0), aw, w)),
    ex("trunc", |w, _, x| ops::trunc_arg(&a(x, 0), w)),
    Rule {
        name: "fshl",
        form: Form::Funnel(Intrinsic::Fshl),
        pre: &[],
    },
    Rule {
        name: "fshr",
        form: Form::Funnel(Intrinsic::Fshr),
        pre: &[],
    },
    ex("umin", |w, aw, x| call(Intrinsic::Umin)(w, aw, x)),
    ex("umax", |w, aw, x| call(Intrinsic::Umax)(w, aw, x)),
    ex("smin", |w, aw, x| call(Intrinsic::Smin)(w, aw, x)),
    ex("smax", |w, aw, x| call(Intrinsic::Smax)(w, aw, x)),
    ex("abs", |w, aw, x| call(Intrinsic::Abs)(w, aw, x)),
    ex("bitreverse", |w, aw, x| {
        call(Intrinsic::Bitreverse)(w, aw, x)
    }),
    ex("bswap", |w, aw, x| call(Intrinsic::Bswap)(w, aw, x)),
    ex("scmp", |w, aw, x| call(Intrinsic::Scmp)(w, aw, x)),
    ex("ctpop", |w, aw, x| call(Intrinsic::Ctpop)(w, aw, x)),
    ex("usub.sat", |w, aw, x| call(Intrinsic::UsubSat)(w, aw, x)),
    Rule {
        name: "ctlz",
        form: Form::Ctlz,
        pre: &[],
    },
    ex("sadd.overflow", |w, aw, x| {
        call(Intrinsic::SaddOverflow)(w, aw, x)
    }),
    ex("ssub.overflow", |w, aw, x| {
        call(Intrinsic::SsubOverflow)(w, aw, x)
    }),
    Rule {
        name: "udiv",
        form: Form::Divide(Div::Udiv),
        pre: &[Pre::DivisorNonzero],
    },
    Rule {
        name: "urem",
        form: Form::Divide(Div::Urem),
        pre: &[Pre::DivisorNonzero],
    },
    Rule {
        name: "load",
        form: Form::Load,
        pre: &[],
    },
    Rule {
        name: "store",
        form: Form::Store,
        pre: &[],
    },
    Rule {
        name: "call",
        form: Form::Call,
        pre: &[],
    },
];

/// The rule named `name`.
pub fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.name == name)
}

/// The name of the rule the lifter takes for `op`.
pub fn name(op: &Op) -> &'static str {
    match op {
        Op::Bin(b, _, _) => match b {
            Bin::Add => "add",
            Bin::Sub => "sub",
            Bin::Mul => "mul",
            Bin::Xor => "xor",
            Bin::And => "and",
            Bin::Or => "or",
            Bin::Shl => "shl",
            Bin::Lshr => "lshr",
            Bin::Ashr => "ashr",
        },
        Op::Icmp(p, _, _) => match p {
            Pred::Eq => "icmp.eq",
            Pred::Ne => "icmp.ne",
            Pred::Ugt => "icmp.ugt",
            Pred::Uge => "icmp.uge",
            Pred::Ult => "icmp.ult",
            Pred::Ule => "icmp.ule",
            Pred::Sgt => "icmp.sgt",
            Pred::Sge => "icmp.sge",
            Pred::Slt => "icmp.slt",
            Pred::Sle => "icmp.sle",
        },
        Op::Select(..) => "select",
        Op::Zext(_) => "zext",
        Op::Sext(_) => "sext",
        Op::Trunc(_) => "trunc",
        Op::Freeze(_) => "freeze",
        Op::Intrinsic(f, _) => match f {
            Intrinsic::Fshl => "fshl",
            Intrinsic::Fshr => "fshr",
            Intrinsic::Umin => "umin",
            Intrinsic::Umax => "umax",
            Intrinsic::Smin => "smin",
            Intrinsic::Smax => "smax",
            Intrinsic::Abs => "abs",
            Intrinsic::Bitreverse => "bitreverse",
            Intrinsic::Bswap => "bswap",
            Intrinsic::Scmp => "scmp",
            Intrinsic::Ctpop => "ctpop",
            Intrinsic::UsubSat => "usub.sat",
            Intrinsic::Ctlz => "ctlz",
            Intrinsic::SaddOverflow => "sadd.overflow",
            Intrinsic::SsubOverflow => "ssub.overflow",
        },
        Op::Div(Div::Udiv, _, _) => "udiv",
        Op::Div(Div::Urem, _, _) => "urem",
        Op::Load(..) => "load",
        Op::Store(..) => "store",
        Op::Call(..) => "call",
    }
}

/// The rule the lifter takes for `inst` (`None` only when [`name`] gives
/// a name the table lacks, which a Tier 1 test refuses).
pub fn of(inst: &Inst) -> Option<&'static Rule> {
    rule(name(&inst.op))
}

/// The low 31 bits of a reflected-CRC polynomial `K` (bit 31 set): the
/// constant [`crc_step`] adds under its control bit (#749).
pub const CRC_LOW: u32 = 0x7fff_ffff;

/// The statements of a reflected-CRC bit step in place (#749,
/// `crate::inplace`'s `crc`): `x' = (x >> 1) ^ (c ? K : 0)` with
/// `c = (x & 1) ^ d` and bit 31 of `K` set, on state variable `x` and a
/// clean temporary `t` (0 before, 0 after):
/// `[x ^= d;] x rotr= 1; t ^= x >> 31; x ^= (0 - t) & k; t ^= x >> 31`,
/// `k` the polynomial's low 31 bits ([`CRC_LOW`]) as a literal or as the
/// variable that holds it. The rotation leaves `c` in bit 31, which the
/// update does not change, so `t` reads `c` twice. recant-smt's
/// `lift_loop_crc` matches its instances and proves this template on its
/// own operands.
pub fn crc_step(x: &str, t: &str, d: Option<Expr>, k: Expr) -> Vec<Stmt> {
    let top = || ops::shift(ShiftOp::Right, ops::var(x), 31);
    let mask = ops::bin(
        BinOp::And,
        ops::bin(BinOp::Sub, ops::lit(0), ops::var(t)),
        k,
    );
    let mut out: Vec<Stmt> = d.map(|d| update(UpdateOp::Xor, x, d)).into_iter().collect();
    out.push(update(UpdateOp::Rotr, x, ops::lit(1)));
    out.push(update(UpdateOp::Xor, t, top()));
    out.push(update(UpdateOp::Xor, x, mask));
    out.push(update(UpdateOp::Xor, t, top()));
    out
}

/// One reflected-CRC byte step (#765): inject the zero-extended byte once
/// (`x ^= byte`), then 8 zero-data [`crc_step`]s (33 statements). The
/// data bit of step `m` is bit `m` of the byte; xored into `x` up front it
/// reaches bit 0 at step `m`, so the chain is the 8 steps with data.
pub fn crc_byte(x: &str, t: &str, byte: Expr, k: Expr) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(33);
    out.push(update(UpdateOp::Xor, x, byte));
    for _ in 0..8 {
        out.extend(crc_step(x, t, None, k.clone()));
    }
    out
}

/// One reflected-CRC byte step on a byte loaded straight into the state
/// (#777): rule [`load`]'s `x ^= m[base + bounded(idx)]` in place of
/// `x ^= byte`, then 8 zero-data [`crc_step`]s (33 statements, no byte
/// temporary, one memory access).
pub fn crc_byte_mem(x: &str, t: &str, mem: (u32, u32), idx: Expr, k: Expr) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(33);
    out.push(load(x, mem, idx));
    for _ in 0..8 {
        out.extend(crc_step(x, t, None, k.clone()));
    }
    out
}

/// The statement of rule `load`: `v ^= m[e]` (MXOR) at [`crate::store::bounded_address`]
/// for `(base, len)` (`len == 0` when unmasked, as for a slice).
pub fn load(v: &str, (base, len): (u32, u32), x: Expr) -> Stmt {
    let e = crate::store::bounded_address(base, len, x);
    stmt(StmtKind::Mem {
        op: recant_syntax::ast::MemOp::Xor,
        x: recant_syntax::ast::Name {
            text: v.to_string(),
            span: recant_syntax::span::Span::default(),
        },
        e,
    })
}

/// The statements of a read-modify-write of a `w`-bit word (`crate::rmw`,
/// #432, #482): `h <=> m[a]; h += c; h <=> m[a]` at 32 bits, and below 32
/// bits `h <=> m[a]; h rotl= 32 - w; h += c << (32 - w); h rotr= 32 - w;
/// h <=> m[a]` (a literal `c` shifted in place), `h` a fresh carrier (0
/// before, 0 after). recant-smt's `lift_rmw` matches its instances and
/// proves this template on its own operands.
pub fn rmw(w: u32, h: &str, a: Expr, c: &Expr) -> Vec<Stmt> {
    let exch = || {
        stmt(StmtKind::Mem {
            op: recant_syntax::ast::MemOp::Exch,
            x: recant_syntax::ast::Name {
                text: h.to_string(),
                span: recant_syntax::span::Span::default(),
            },
            e: a.clone(),
        })
    };
    if w >= 32 {
        return vec![exch(), update(UpdateOp::Add, h, c.clone()), exch()];
    }
    let s = 32 - w;
    let added = match &c.kind {
        recant_syntax::ast::ExprKind::Lit(k) => ops::lit(k << s),
        _ => shift_left(c.clone(), s),
    };
    vec![
        exch(),
        update(UpdateOp::Rotl, h, ops::lit(s)),
        update(UpdateOp::Add, h, added),
        update(UpdateOp::Rotr, h, ops::lit(s)),
        exch(),
    ]
}

/// The load of a division (`crate::divide`): scratch `R` (0 before) gets
/// the dividend, `R ^= a`. A step template of the table, as are
/// [`div_carry`], [`div_take`] and [`div_end`] (recant-smt's `lift_div`
/// proves each).
pub fn div_load(a: &Arg) -> Expr {
    a.e.clone()
}

/// The carry of step `i`, bit `i` of the quotient, in place in the
/// quotient's scratch `Q` (`Q ^= c`): `c = ((R >> i) < b) << i ^ 2^i`, so
/// `2^i` when `R >= b * 2^i`, with no carry out of the word. (Not `!(..)
/// << i`: the backend gives `!` a temporary and a literal, #366.)
pub fn div_carry(i: u32, b: &Arg, r: Expr) -> Expr {
    let below = ops::bin(BinOp::Lt, shift_right(r, i), b.e.clone());
    ops::bin(BinOp::Xor, shift_left(below, i), ops::lit(1 << i))
}

/// What step `i` takes from the remainder `R` (`R -= t`), read from bit
/// `i` of the quotient `q` once [`div_carry`] set it: `t = b * (q & 2^i)`,
/// `b 2^i` or 0 (one multiply-accumulate in the backend).
pub fn div_take(i: u32, b: &Arg, q: Expr) -> Expr {
    ops::bin(
        BinOp::Mul,
        b.e.clone(),
        ops::bin(BinOp::And, q, ops::lit(1 << i)),
    )
}

/// The end template of a division: the quotient's scratch `q` (`Udiv`)
/// or the remainder's `r` (`Urem`).
pub fn div_end(d: Div, q: Expr, r: Expr) -> Expr {
    match d {
        Div::Udiv => q,
        Div::Urem => r,
    }
}

/// A division by the constant `c` (masked to `w`) as one expression, or
/// `None` for the steps. A power of two is a shift or a mask. Any other
/// constant is a multiply by its reciprocal (Granlund and Montgomery, PLDI
/// 1994, as in Hacker's Delight §10-8), `q = (a * M) >> s` and
/// `r = a - q * c`, when that product fits in the word for every
/// `a < 2^w`: one 32-bit multiply and one shift, at 16 bits or fewer (the
/// widths recant-smt's `lift_div_sweep` measures). Otherwise the steps:
/// the product's high word, built from 16-bit products, has lemmas Z3 does
/// not decide at 32 bits (#366). And for 0, LLVM's undefined behaviour.
pub fn div_const(d: Div, w: u32, a: &Arg, c: u32) -> Option<Expr> {
    let c = c & ops::mask(w);
    if c == 0 {
        return None;
    }
    if c.is_power_of_two() {
        return Some(match d {
            Div::Udiv => shift_right(a.e.clone(), c.trailing_zeros()),
            Div::Urem => ops::bin(BinOp::And, a.e.clone(), ops::lit(c - 1)),
        });
    }
    let (s, m) = reciprocal(w, c)?;
    let q = shift_right(ops::bin(BinOp::Mul, a.e.clone(), ops::lit(m)), s);
    Some(match d {
        Div::Udiv => q,
        Div::Urem => ops::bin(
            BinOp::Sub,
            a.e.clone(),
            ops::bin(BinOp::Mul, q, ops::lit(c)),
        ),
    })
}

/// The reciprocal `(s, M)` of `c` at width `w <= 16`, if one fits: the
/// least `s < 32` whose `M = ceil(2^s / c)` is exact on every `a < 2^w`
/// (`(2^w - 1) * (M c - 2^s) < 2^s`, so `floor(a M / 2^s) = floor(a / c)`)
/// and whose product `(2^w - 1) * M` stays below `2^32`.
pub fn reciprocal(w: u32, c: u32) -> Option<(u32, u32)> {
    if w > 16 {
        return None;
    }
    let top = (1u64 << w.min(32)) - 1;
    (0..32).find_map(|s| {
        let m = (1u64 << s).div_ceil(u64::from(c));
        let exact = top * (m * u64::from(c) - (1 << s)) < 1 << s;
        (exact && top * m < 1 << 32).then_some((s, m as u32))
    })
}

fn shift_right(e: Expr, k: u32) -> Expr {
    match k {
        0 => e,
        k => ops::shift(ShiftOp::Right, e, k),
    }
}

fn shift_left(e: Expr, k: u32) -> Expr {
    match k {
        0 => e,
        k => ops::shift(ShiftOp::Left, e, k),
    }
}

/// The steps of a shift `op` (`shl`, `lshr` or `ashr`) of `a` by the
/// value `n` at width `w` (#367), on two words that are 0 before: `m`,
/// its own ancilla, and `t`, the value's, which holds the result after
/// them. R-MIR has no shift by a value, but it turns a word by one
/// (`rotl=`, `rotr=`: the backend's five-stage rotation), so:
///
/// ```text
/// m ^= 1; m rotl= n                      m = 2^n
/// shl:  t ^= a * m                       one multiply-accumulate, masked
/// lshr: t ^= a & (0 - m); t rotr= n      a's bits from n up, turned down
/// ashr: the lshr of a ^ s, then t ^= s   s the sign word
/// ```
///
/// For `n < w` each is the shift (a `w`-bit value below `2^w` keeps its
/// result below `2^w`); `n >= w` is poison in LLVM, and the word is still
/// below `2^w`. Both words keep their values to the end of the compute
/// half, Bennett style. A shift template of the table, proved for each
/// instance (recant-smt's `lift_shift`).
///
/// At `w = 64` (#488, `crate::low64`) the words hold the low 32 bits of
/// `a` and `n`, and `shl`'s word is the low word of the 64-bit shift:
/// `t ^= (a * m) * (n < 32)`. For `32 <= n < 64` the low word is 0, not
/// poison, while `m` turns by `n mod 32`; a run with `n >= 2^32` or
/// `n >= 64` is poison in LLVM.
pub fn shift_steps(op: Bin, w: u32, a: &Arg, n: &Arg, m: &str, t: &str) -> Vec<Stmt> {
    let mut steps = vec![
        update(UpdateOp::Xor, m, ops::lit(1)),
        update(UpdateOp::Rotl, m, n.e.clone()),
    ];
    if op == Bin::Shl {
        let mut word = ops::fit(ops::bin(BinOp::Mul, a.e.clone(), ops::var(m)), w);
        if w == 64 {
            let short = ops::bin(BinOp::Lt, n.e.clone(), ops::lit(32));
            word = ops::bin(BinOp::Mul, word, short);
        }
        steps.push(update(UpdateOp::Xor, t, word));
        return steps;
    }
    let sign = (op == Bin::Ashr).then(|| ops::sign_word(&a.e, w));
    let x = match &sign {
        Some(s) => ops::bin(BinOp::Xor, a.e.clone(), s.clone()),
        None => a.e.clone(),
    };
    let high = ops::bin(BinOp::Sub, ops::lit(0), ops::var(m));
    steps.push(update(UpdateOp::Xor, t, ops::bin(BinOp::And, x, high)));
    steps.push(update(UpdateOp::Rotr, t, n.e.clone()));
    steps.extend(sign.map(|s| update(UpdateOp::Xor, t, s)));
    steps
}

/// The steps of a funnel shift `f` (`llvm.fshl` or `llvm.fshr`) of `a` and
/// `b` by the value `n` at width `w` (#608), on two words that are 0
/// before: `m`, its own ancilla (`2^k`, `k = n & (w - 1)`), and `t`, the
/// value's, which holds the result after them.
///
/// ```text
/// amt = n (w = 32), else n & (w - 1)
/// m ^= 1; m rotl= amt                        m = 2^k, 0 <= k < w
/// w = 32, fshl: t ^= b; t rotl= n; t ^= (a ^ b) * m
/// w = 32, fshr: t ^= a ^ ((a ^ b) & (0 - m)); t rotr= n
/// w < 32, fshl: t ^= (((a << w) | b) * m) >> w & (2^w - 1)
/// w < 32, fshr: t ^= ((a << w) | b) & ((2^w - 1) * m); t rotr= amt
/// ```
///
/// At `w = 32`, `(a ^ b) * 2^k` cancels `b << k` and puts `a << k` in bits
/// `k..31` while leaving `b >> (32 - k)` in `0..k - 1` (at `k = 0`, `b ^
/// (a ^ b) = a`). For `fshr`, `0 - m` masks bits `k..31` (`0..31` at `k =
/// 0`) from `b` and `0..k - 1` from `a` before turning right by `k`. Below
/// 32 bits (`w` in `{1, 8, 16}`), `(a << w) | b` fits in one 32-bit word.
/// The steps of a 32-bit funnel shift whose two data operands are identical
/// (`llvm.fshl.i32(a, a, n)` or `llvm.fshr.i32(a, a, n)`): a single rotation
/// into `t` with no power-of-two scratch ancilla.
pub fn funnel_rotate_steps(f: Intrinsic, a: &Arg, n: &Arg, t: &str) -> Vec<Stmt> {
    let op = match f {
        Intrinsic::Fshl => UpdateOp::Rotl,
        _ => UpdateOp::Rotr,
    };
    vec![
        update(UpdateOp::Xor, t, a.e.clone()),
        update(op, t, n.e.clone()),
    ]
}

/// The steps of a general funnel shift `llvm.fshl`/`llvm.fshr(a, b, n)` at
/// width `w`, using shift mask ancilla `m` and output ancilla `t`.
pub fn funnel_steps(
    f: Intrinsic,
    w: u32,
    a: &Arg,
    b: &Arg,
    n: &Arg,
    m: &str,
    t: &str,
) -> Vec<Stmt> {
    let amt = match w >= 32 {
        true => n.e.clone(),
        false => ops::bin(BinOp::And, n.e.clone(), ops::lit(w - 1)),
    };
    let mut steps = vec![
        update(UpdateOp::Xor, m, ops::lit(1)),
        update(UpdateOp::Rotl, m, amt.clone()),
    ];
    if w >= 32 {
        let diff = ops::bin(BinOp::Xor, a.e.clone(), b.e.clone());
        match f {
            Intrinsic::Fshl => {
                steps.push(update(UpdateOp::Xor, t, b.e.clone()));
                steps.push(update(UpdateOp::Rotl, t, amt));
                steps.push(update(
                    UpdateOp::Xor,
                    t,
                    ops::bin(BinOp::Mul, diff, ops::var(m)),
                ));
            }
            _ => {
                let high = ops::bin(BinOp::Sub, ops::lit(0), ops::var(m));
                let sel = ops::bin(BinOp::Xor, a.e.clone(), ops::bin(BinOp::And, diff, high));
                steps.push(update(UpdateOp::Xor, t, sel));
                steps.push(update(UpdateOp::Rotr, t, amt));
            }
        }
        return steps;
    }
    let ab = ops::bin(BinOp::Or, shift_left(a.e.clone(), w), b.e.clone());
    match f {
        Intrinsic::Fshl => {
            let word = ops::fit(shift_right(ops::bin(BinOp::Mul, ab, ops::var(m)), w), w);
            steps.push(update(UpdateOp::Xor, t, word));
        }
        _ => {
            let mask = ops::bin(BinOp::Mul, ops::lit(ops::mask(w)), ops::var(m));
            steps.push(update(UpdateOp::Xor, t, ops::bin(BinOp::And, ab, mask)));
            steps.push(update(UpdateOp::Rotr, t, amt));
        }
    }
    steps
}

/// The steps of `llvm.ctlz.i32(a, false)` (#640), on five words that are 0
/// before: `y = [y0, y1, y2, y3]` (the four stage ancillas) and `t` (the
/// value's ancilla, holding the leading-zero count in `0..=32` after them).
///
/// Branchless 5-stage binary-search shift/compare tree (16, 8, 4, 2, 1 +
/// `x == 0 => 32`), with zero multiplications (`select` on `Eq` lowers to
/// `CSWAP` in PISA-T and `ite` in QF_BV):
///
/// ```text
/// c16 = (x  >> 16) == 0;  y0 ^= select(c16, x  << 16, x)
/// c8  = (y0 >> 24) == 0;  y1 ^= select(c8,  y0 <<  8, y0)
/// c4  = (y1 >> 28) == 0;  y2 ^= select(c4,  y1 <<  4, y1)
/// c2  = (y2 >> 30) == 0;  y3 ^= select(c2,  y2 <<  2, y2)
/// c1  = (y3 >> 31) == 0
/// t ^= c16 << 4;  t ^= c8 << 3;  t ^= c4 << 2;  t ^= c2 << 1;  t ^= c1
/// t += (x == 0)
/// ```
pub fn ctlz_steps(a: &Arg, y: [&str; 4], t: &str) -> Vec<Stmt> {
    let stage = |src: &Expr, shift_amt: u32| {
        let zero_hi = ops::bin(
            BinOp::Eq,
            shift_right(src.clone(), 32 - shift_amt),
            ops::lit(0),
        );
        let shifted = ops::select(
            zero_hi.clone(),
            shift_left(src.clone(), shift_amt),
            src.clone(),
        );
        (zero_hi, shifted)
    };
    let (c16, next16) = stage(&a.e, 16);
    let y0 = ops::var(y[0]);
    let (c8, next8) = stage(&y0, 8);
    let y1 = ops::var(y[1]);
    let (c4, next4) = stage(&y1, 4);
    let y2 = ops::var(y[2]);
    let (c2, next2) = stage(&y2, 2);
    let y3 = ops::var(y[3]);
    let c1 = ops::bin(BinOp::Eq, shift_right(y3, 31), ops::lit(0));
    let is_zero = ops::bin(BinOp::Eq, a.e.clone(), ops::lit(0));
    vec![
        update(UpdateOp::Xor, y[0], next16),
        update(UpdateOp::Xor, y[1], next8),
        update(UpdateOp::Xor, y[2], next4),
        update(UpdateOp::Xor, y[3], next2),
        update(UpdateOp::Xor, t, shift_left(c16, 4)),
        update(UpdateOp::Xor, t, shift_left(c8, 3)),
        update(UpdateOp::Xor, t, shift_left(c4, 2)),
        update(UpdateOp::Xor, t, shift_left(c2, 1)),
        update(UpdateOp::Xor, t, c1),
        update(UpdateOp::Add, t, is_zero),
    ]
}

/// The mark of an unrolled iteration's start (`crate::unroll`), on its
/// own counter `k`: `from k == 0 do k += 1 loop skip until 1`. From `k`
/// = 0 it ends with `k` = 1 and changes nothing else; it is a loop top,
/// where the lifter states the relation. A control template of the table,
/// proved once (recant-smt's `lift_marks`).
pub fn mark(k: &str) -> Stmt {
    stmt(StmtKind::Loop {
        a: ops::bin(BinOp::Eq, ops::var(k), ops::lit(0)),
        b: vec![update(UpdateOp::Add, k, ops::lit(1))],
        r: Vec::new(),
        c: ops::lit(1),
    })
}

/// The stop past an unrolled loop's last iteration (`Term::Stop`), on
/// `s`: `if 1 then s += 1 else s -= 1 fi 0`. The exit assertion fails, so
/// every run stops there with `SAssert` (and so does its inverse, `if 0
/// ... fi 1`). The arms are not empty: recant-smt's backend-sim refutes a
/// literal exit assertion after empty arms, though the emulator stops
/// there too (#156). A control template of the table, proved once.
pub fn stop(s: &str) -> Stmt {
    stmt(StmtKind::If {
        c: ops::lit(1),
        t: vec![update(UpdateOp::Add, s, ops::lit(1))],
        f: vec![update(UpdateOp::Sub, s, ops::lit(1))],
        d: ops::lit(0),
    })
}

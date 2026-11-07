//! The R-MIR data structures: a module of procedures, each a set of basic
//! blocks; a block is a head [`Link`], a list of [`Instr`]s and a tail
//! [`Link`]. The crate documentation (README.md) gives the meaning.
//!
//! The operators are the ones of the syntax ([`UpdateOp`], [`BinOp`],
//! [`ShiftOp`]), which are core.bend's `Op` and `Exp` constructors, so no
//! operator list is restated here.

pub use recant_syntax::ast::{BinOp, ShiftOp, UpdateOp};
use std::sync::Arc;

/// An SSA value of a procedure: defined once, consumed once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Value(pub u32);

/// A control-flow label of a procedure: it occurs in exactly one tail (the
/// jump to it) and exactly one head (the entry it lands on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label(pub u32);

/// The direction of a call or a run: forward, or backward (the inverse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// `call`, a forward run.
    Forward,
    /// `uncall`, a backward run.
    Backward,
}

impl Dir {
    /// The other direction.
    pub fn flip(self) -> Dir {
        match self {
            Dir::Forward => Dir::Backward,
            Dir::Backward => Dir::Forward,
        }
    }
}

/// A read-only expression over values (core `Exp`, with values in place of
/// store variables). Evaluating one consumes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expr {
    /// A 32-bit literal.
    Lit(u32),
    /// The word a value holds.
    Val(Value),
    /// `a op b`.
    Bin(BinOp, Box<Expr>, Box<Expr>),
    /// Logical not: 1 if the operand is 0, else 0.
    Not(Box<Expr>),
    /// A shift by a constant.
    Shift(ShiftOp, Box<Expr>, u32),
}

impl Expr {
    /// Call `f` on every value the expression reads, in order.
    pub fn each_value(&self, f: &mut impl FnMut(Value)) {
        match self {
            Expr::Lit(_) => {}
            Expr::Val(v) => f(*v),
            Expr::Bin(_, a, b) => {
                a.each_value(f);
                b.each_value(f);
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => a.each_value(f),
        }
    }

    /// Does the expression read `v`?
    pub fn reads(&self, v: Value) -> bool {
        let mut found = false;
        self.each_value(&mut |w| found |= w == v);
        found
    }
}

/// An instruction. Each one consumes some values and defines as many new
/// ones; its inverse swaps the two lists (`crate::invert`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instr {
    /// `dst := src op e`: consumes `src`, defines `dst`; `e` is read and must
    /// not read `src` (core R-CHK).
    Update {
        /// The operator.
        op: UpdateOp,
        /// The value defined.
        dst: Value,
        /// The value consumed.
        src: Value,
        /// The operand.
        e: Expr,
    },
    /// `(dst.0, dst.1) := swap(src.0, src.1)`: `dst.0` gets the word of
    /// `src.1` and `dst.1` the word of `src.0` (core's derived `swap`).
    Swap {
        /// The values defined.
        dst: (Value, Value),
        /// The values consumed.
        src: (Value, Value),
    },
    /// `results := call p(args)` (or `uncall`): consumes one value per store
    /// variable and defines one per store variable.
    Call {
        /// `call` or `uncall`.
        dir: Dir,
        /// The procedure's index in the table.
        proc: usize,
        /// The values consumed, in store order.
        args: Vec<Value>,
        /// The values defined, in store order.
        results: Vec<Value>,
    },
    /// `dst := src <=> m[addr]` or `dst := src ^ m[addr]`: consumes `src`,
    /// defines `dst`; `addr` is read and must not read `src` (core R-CHK).
    /// The data memory is the run's, words `[0, msize)`.
    Mem {
        /// `EXCH` or `MXOR`.
        op: MemOp,
        /// The value defined.
        dst: Value,
        /// The value consumed.
        src: Value,
        /// The address.
        addr: Expr,
    },
    /// `dst := park(src)`, `wake`, `burn` or `unburn`: consumes `src`,
    /// defines `dst` with the same word (0 after `burn`) and the new park
    /// flag.
    Flag {
        /// What it does.
        op: FlagOp,
        /// The value defined.
        dst: Value,
        /// The value consumed.
        src: Value,
    },
}

/// A data-memory instruction (core.bend `SExch`, `SMxor`; rule R-MEM).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemOp {
    /// `x <=> m[e]`: the value and the memory word exchange their words
    /// (PISA-T `EXCH`).
    Exch,
    /// `x ^= m[e]`: the value is xored with the memory word (PISA-T
    /// `MXOR`).
    Xor,
}

/// A park-flag instruction (core.bend `SPark`, `SWake`, `SBurn`,
/// `SUnburn`; rules R-PARK, R-BURN, R-HORIZON).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlagOp {
    /// `park x` (`z` false: at the peak, PISA-T `PARK`) or `parkz x` (`z`
    /// true: NullZero, `PARKZ`, which needs the word 0).
    Park {
        /// NullZero.
        z: bool,
    },
    /// `wake x` or `wakez x`: needs the value parked in the same mode.
    Wake {
        /// NullZero.
        z: bool,
    },
    /// `burn x`: the value becomes 0 (a horizon, PISA-T `BURN`).
    Burn,
    /// The inverse of `burn x`: it stops with `SHorizon`. Only the
    /// inversion writes it.
    Unburn,
}

/// The control structure a [`Fork`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// An `if`: as a tail, the entry condition; as a head, the exit
    /// assertion.
    If,
    /// A loop: as a head, the entry assertion at the loop's top; as a tail,
    /// the exit condition.
    Loop,
}

/// A two-way link: a conditional jump (as a tail) or a conditional entry
/// (as a head). `labels[0]` goes with a true `cond`, `labels[1]` with a
/// false one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fork {
    /// `if` or loop.
    pub region: Region,
    /// The condition (a tail) or assertion (a head), over `values`.
    pub cond: Expr,
    /// The labels for true and for false.
    pub labels: [Label; 2],
    /// The values passed (a tail consumes them, a head defines them).
    pub values: Vec<Value>,
}

/// How a block begins (as its head) or ends (as its tail). A head defines
/// its values, a tail consumes them. Inverting a block swaps head and tail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// The procedure's entry (`begin`, a head) or exit (`end`, a tail).
    Ends(Vec<Value>),
    /// An unconditional entry from, or jump to, a label.
    Jump(Label, Vec<Value>),
    /// A conditional entry or jump.
    Fork(Fork),
}

impl Link {
    /// The values the link passes.
    pub fn values(&self) -> &[Value] {
        match self {
            Link::Ends(v) | Link::Jump(_, v) => v,
            Link::Fork(f) => &f.values,
        }
    }

    /// The labels the link names.
    pub fn labels(&self) -> &[Label] {
        match self {
            Link::Ends(_) => &[],
            Link::Jump(l, _) => std::slice::from_ref(l),
            Link::Fork(f) => &f.labels,
        }
    }
}

/// A basic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// How it begins.
    pub head: Link,
    /// Its instructions, in forward order.
    pub body: Vec<Instr>,
    /// How it ends.
    pub tail: Link,
}

/// A procedure: its name and blocks. Values and labels are local to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    /// The name.
    pub name: String,
    /// The blocks (the order is layout only; links give control flow).
    /// Each is shared (issue #250): a copy of the procedure shares its
    /// blocks, and a change copies only the block it changes
    /// (`Arc::make_mut`). `Debug` and `==` are those of the blocks.
    pub blocks: Vec<Arc<Block>>,
}

/// A program: the store's variables, the procedure table and `main`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The store's variable names; every link passes one value per name.
    pub vars: Vec<String>,
    /// The procedure table (core `Procs`): `call` names an index.
    pub procs: Vec<Proc>,
    /// The program; it is not in the table.
    pub main: Proc,
}

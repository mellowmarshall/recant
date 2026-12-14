//! The R-MIR data structures: a module of procedures, each a set of basic
//! blocks; a block is a head [`Link`], a list of [`Instr`]s and a tail
//! [`Link`]. The crate documentation (README.md) gives the meaning.
//!
//! The operators are the ones of the syntax ([`UpdateOp`], [`BinOp`],
//! [`ShiftOp`], [`MemOp`]), which are core.bend's `Op` and `Exp` constructors, so no
//! operator list is restated here.

pub use recant_ast::ast::{BinOp, Lane, MemOp, ShiftOp, UpdateOp, WideOp};
use std::sync::Arc;

mod values;
pub use values::Values;

/// An SSA value of a procedure: defined once, consumed once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Value(pub u32);

/// A control-flow label of a procedure: it occurs in exactly one tail (the
/// jump to it) and exactly one head (the entry it lands on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label(pub u32);

/// The direction of a call or a run: forward, or backward (the inverse).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    #[doc = "One lane of a 64-bit operation on the lane pairs `(a.lo, a.hi)` and `(b.lo, b.hi)`, in that order."]
    Wide(Lane, Box<[Expr; 4]>),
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
            Expr::Wide(_, args) => args.iter().for_each(|a| a.each_value(f)),
        }
    }

    #[doc = "Whether the expression contains a binary operation that matches the predicate."]
    pub fn any_bin(&self, matches: impl Fn(BinOp) -> bool + Copy) -> bool {
        match self {
            Self::Bin(op, a, b) => matches(*op) || a.any_bin(matches) || b.any_bin(matches),
            Self::Not(a) | Self::Shift(_, a, _) => a.any_bin(matches),
            Self::Wide(_, args) => args.iter().any(|a| a.any_bin(matches)),
            Self::Lit(_) | Self::Val(_) => false,
        }
    }

    #[doc = "Whether the expression contains a 64-bit lane operation that matches the predicate."]
    pub fn any_wide(&self, matches: impl Fn(WideOp) -> bool + Copy) -> bool {
        match self {
            Self::Wide(lane, args) => matches(lane.op) || args.iter().any(|a| a.any_wide(matches)),
            Self::Bin(_, a, b) => a.any_wide(matches) || b.any_wide(matches),
            Self::Not(a) | Self::Shift(_, a, _) => a.any_wide(matches),
            Self::Lit(_) | Self::Val(_) => false,
        }
    }

    #[doc = "Whether evaluation can stop with an arithmetic assertion."]
    pub fn can_assert(&self) -> bool {
        self.any_bin(BinOp::is_partial) || self.any_wide(WideOp::is_partial)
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
        args: Values,
        /// The values defined, in store order.
        results: Values,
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
    #[doc = "A park operation or horizon on one slot, consuming src and defining dst."]
    #[doc = "The operation can change the slot's word or flag, or transfer a word across the I/O boundary."]
    Flag {
        /// What it does.
        op: FlagOp,
        /// The value defined.
        dst: Value,
        /// The value consumed.
        src: Value,
    },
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
    /// The inverse of `burn x`: it stops with `SHorizon`. The surface
    /// syntax has no form for it, so the lowering never writes it; the
    /// inversion does, and the R-MIR text form reads it, so an inverted
    /// module prints and reads back.
    Unburn,
    #[doc = "Replace a zero word with the next input word."]
    InExch,
    #[doc = "XOR 1 into the word when no input word is left, else 0."]
    InEnd,
    #[doc = "Append the word to the output log."]
    OutCommit,
    #[doc = "The inverse of in_exch, which stops at the horizon."]
    UnInExch,
    #[doc = "The inverse of in_end, which stops at the horizon."]
    UnInEnd,
    #[doc = "The inverse of out_commit, which stops at the horizon."]
    UnOutCommit,
}

impl FlagOp {
    #[doc = "Whether the operation is an I/O horizon or its inverse."]
    pub fn is_io(self) -> bool {
        matches!(
            self,
            Self::InExch
                | Self::InEnd
                | Self::OutCommit
                | Self::UnInExch
                | Self::UnInEnd
                | Self::UnOutCommit
        )
    }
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
    pub values: Values,
}

/// How a block begins (as its head) or ends (as its tail). A head defines
/// its values, a tail consumes them. Inverting a block swaps head and tail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// The procedure's entry (`begin`, a head) or exit (`end`, a tail).
    Ends(Values),
    /// An unconditional entry from, or jump to, a label.
    Jump(Label, Values),
    /// A conditional entry or jump.
    Fork(Fork),
}

impl Link {
    /// The values the link passes.
    pub fn values(&self) -> &Values {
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
    #[doc = "Store indices borrowed read-only for this procedure, in store order."]
    pub borrowed: Vec<usize>,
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

impl Module {
    /// Does any procedure exchange or xor with the data memory?
    pub fn uses_memory(&self) -> bool {
        self.procs
            .iter()
            .chain([&self.main])
            .flat_map(|p| &p.blocks)
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Mem { .. })))
    }

    /// The data memory a store may leave out at its end
    /// ([`recant_ast::runs::filled`], #2012): the words of the declared
    /// `arrays` when the program uses the memory, else 0 (raw `m[e]` and no
    /// arrays: the memory is the words the store gives).
    pub fn declared_memory(&self, arrays: &[recant_ast::contracts::Region]) -> usize {
        match self.uses_memory() {
            true => recant_ast::contracts::declared_words(arrays).unwrap_or(0) as usize,
            false => 0,
        }
    }

    #[doc = "Whether any procedure contains an I/O horizon or its inverse."]
    pub fn has_io(&self) -> bool {
        self.procs
            .iter()
            .chain([&self.main])
            .flat_map(|p| &p.blocks)
            .flat_map(|b| &b.body)
            .any(|i| matches!(i, Instr::Flag { op, .. } if op.is_io()))
    }
}

impl Module {
    #[doc = "Count the word slots that hold synthesized branch tokens."]
    pub fn branch_token_words(&self) -> usize {
        self.vars
            .iter()
            .filter(|name| name.starts_with("$branch"))
            .count()
    }

    #[doc = "Whether any instruction or branch expression matches the predicate."]
    pub fn any_expr(&self, matches: impl Fn(&Expr) -> bool) -> bool {
        self.procs
            .iter()
            .chain([&self.main])
            .flat_map(|p| &p.blocks)
            .any(|b| {
                [&b.head, &b.tail]
                    .into_iter()
                    .any(|l| matches!(l, Link::Fork(f) if matches(&f.cond)))
                    || b.body.iter().any(|i| match i {
                        Instr::Update { e, .. } | Instr::Mem { addr: e, .. } => matches(e),
                        _ => false,
                    })
            })
    }
}

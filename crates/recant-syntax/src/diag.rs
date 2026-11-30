//! Diagnostics: a stable code, a span and a message. [`CODES`] is the one
//! table of the codes: the identifiers (`R-SYN-001`), the names, the
//! meanings and the core rules all come from it, and so does
//! spec/lang/DIAGNOSTICS.md (`scripts/generate/all.sh` runs
//! `recant-codes`). [`crate::render`] writes diagnostics for people and as
//! JSON.

use crate::span::Span;
use std::fmt;

/// What went wrong: one row of [`CODES`] each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// A character that starts no token.
    BadCharacter,
    /// A number that is malformed or does not fit in 32 bits.
    BadLiteral,
    /// The tokens do not match the grammar.
    Syntax,
    /// The program nests more grammar productions deep, or chains more
    /// operators, than `engine::MAX_DEPTH`.
    TooDeep,
    /// A name declared twice, or two procedures with one name.
    Duplicate,
    /// No procedure named `main`.
    NoMain,
    /// A variable that is not declared (R-BND: `vars_in`, `lt(x, n)`).
    Undeclared,
    /// An update whose expression reads its own variable (R-CHK: `occurs`).
    SelfUpdate,
    /// A swap of a variable with itself (R-SWAP: `x ^= x` fails R-CHK).
    SelfSwap,
    /// A call or uncall of a procedure that is not in the table (R-WF:
    /// `lt(p, np)`).
    UnknownProcedure,
    /// A `local` or `for` name that is a declared variable or a local of
    /// an enclosing scope.
    Shadow,
    /// A `delocal` that names another variable than its `local`.
    UnmatchedDelocal,
    /// A statement in a `for` body that writes the loop index.
    IndexWrite,
    /// A `for` whose lower bound is above its upper bound.
    ForBounds,
    /// A `call` or `uncall` whose argument count does not match the
    /// procedure's parameters, or `main` declared with parameters.
    WrongArity,
    /// A `call` or `uncall` that aliases two arguments or aliases a
    /// declared global referenced by the callee (L2 disjoint aliasing).
    AliasedArgument,
    /// A parameterized procedure that calls or uncalls itself, directly
    /// or through other procedures.
    ParamRecursion,
    /// An `array` declaration with length 0, total declared array memory
    /// past `2^32 - 1` words, or an array argument whose length does not
    /// match the parameter's.
    ArraySize,
    /// Raw `m[e]` in a program that declares an `array`.
    RawMemoryMix,
    /// An array used as a scalar variable, or a non-array indexed or passed
    /// where an array is expected.
    ArrayKind,
    /// A non-const name where a compile-time `const` word is required, or a
    /// `const` written or passed where a mutable variable is expected.
    InvalidConst,
    /// A `struct T x` declaration or parameter naming an undefined struct type.
    UnknownStruct,
    /// A field access `s.f` where struct `s`'s type has no field `f`.
    UnknownField,
    /// A struct used as a scalar variable, a non-struct accessed with `.f`, or
    /// a struct argument whose kind or struct type mismatches the parameter.
    StructKind,
    /// A contract clause names a word that is neither a parameter of its
    /// procedure nor a declared variable, struct field or `const`; or a
    /// parameterized procedure's contract names a declared word.
    ContractScope,
    /// A contract clause written as a statement (an update, a swap, or
    /// `x = e`): a clause is a pure condition.
    ContractEffect,
    /// `old(x)` outside an `ensures` clause, or of a `const`.
    MisplacedOld,
    /// `m[e]` read as a value in a statement's expression.
    MemoryRead,
    /// An `import "path.rc"` that cannot be resolved (missing file, cycle,
    /// empty or non-relative path, or parsed without a source file path).
    Import,
    /// A statement reads or writes a parked variable (R-PARK, design
    /// point 5; R-EXCH, R-MXOR, R-BURN).
    ParkedAccess,
    /// `wake x` or `wakez x` on a live `x` (R-PARK).
    WakeLive,
    /// `wake x` on an `x` parked NullZero, or `wakez x` on one parked at
    /// the peak (R-PARK).
    WakeMode,
    /// `park x` or `parkz x` on a parked `x` (R-PARK).
    ParkParked,
    /// The two arms of an `if` leave different flags (R-IF, R-PARK).
    JoinFlags,
    /// A loop's top has other flags after the body than on entry (R-LOOP,
    /// R-PARK).
    LoopFlags,
    /// A call or uncall whose flags do not match the callee's (R-CALL,
    /// R-UNCALL, R-PARK).
    CallFlags,
    /// `main` ends with a parked variable (R-PARK; a run line's store is
    /// all live).
    EndParked,
    /// A statement's worst-case events (a note of `recant cost`, #390).
    StatementEvents,
    /// A procedure with no worst case (#390).
    Unbounded,
    /// An entry point over its budget (#390).
    OverBudget,
    /// A procedure under `#[deny(thermodynamic_loss)]` that is Tier B (#52).
    ThermodynamicLoss,
    /// More than [`MAX_DIAGNOSTICS`] diagnostics: the rest are not reported.
    TooMany,
}

/// The family of a code: the phase that reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The lexer (`R-LEX`).
    Lexical,
    /// The parser (`R-SYN`).
    Syntax,
    /// The well-formedness check of the core (`R-WF`).
    WellFormed,
    /// The park-flag check on R-MIR, slice 1 of the charge check (`R-CHG`,
    /// #11; `recant_mir::park`).
    Charge,
    /// The worst-case event counts and the entry-point budgets (`R-NRG`,
    /// #390; `recant_mir::cost`, reported by recant-cli).
    Energy,
    /// The bound on the number of diagnostics (`R-LIM`).
    Limit,
}

impl Kind {
    /// The middle part of the code identifiers of the family.
    pub const fn tag(self) -> &'static str {
        match self {
            Kind::Lexical => "LEX",
            Kind::Syntax => "SYN",
            Kind::WellFormed => "WF",
            Kind::Charge => "CHG",
            Kind::Energy => "NRG",
            Kind::Limit => "LIM",
        }
    }

    /// The family's name, as the code table writes it.
    pub const fn title(self) -> &'static str {
        match self {
            Kind::Lexical => "lexical",
            Kind::Syntax => "syntax",
            Kind::WellFormed => "well-formedness",
            Kind::Charge => "charge",
            Kind::Energy => "energy",
            Kind::Limit => "limit",
        }
    }
}

/// One row of the code table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeInfo {
    /// The code.
    pub code: Code,
    /// Its family.
    pub kind: Kind,
    /// Its number within the family (the identifier is
    /// `R-<tag>-<number>`, three digits).
    pub number: u16,
    /// Its short name.
    pub name: &'static str,
    /// What it means, in one line.
    pub meaning: &'static str,
    /// The core rule it stands for, if any.
    pub rule: &'static str,
}

/// The most diagnostics one run reports; the last of them is then
/// [`Code::TooMany`], and reading stops.
pub const MAX_DIAGNOSTICS: usize = 100;

/// The code table, in the order of [`Code`] (row `i` is the code whose
/// discriminant is `i`). The identifiers are stable: a new code takes the
/// next number of its family, and a number is never reused.
pub const CODES: &[CodeInfo] = &[
    row(
        Code::BadCharacter,
        Kind::Lexical,
        1,
        "bad-character",
        "a character that starts no token",
        "",
    ),
    row(
        Code::BadLiteral,
        Kind::Lexical,
        2,
        "bad-literal",
        "a number of 2^32 or more, or a number that runs into a name character",
        "`Word(32n)`",
    ),
    row(
        Code::Syntax,
        Kind::Syntax,
        1,
        "syntax",
        "the tokens do not match the grammar (a missing `fi`, a missing exit assertion, ...)",
        "",
    ),
    row(
        Code::TooDeep,
        Kind::Syntax,
        2,
        "too-deep",
        "the program nests more than 1000 grammar productions deep (a pair of parentheses takes 9, an `if` or a `from` 3, a `!` 1; so about 105 nested parentheses or 325 nested `if`s fit), or an expression chains more than 1000 operators; so no pass can overflow the stack; reading stops",
        "",
    ),
    row(
        Code::Duplicate,
        Kind::WellFormed,
        1,
        "duplicate",
        "a variable, array, const, struct type, struct field, or parameter declared twice, two procedures with one name, or a name collision between declarations",
        "",
    ),
    row(
        Code::NoMain,
        Kind::WellFormed,
        2,
        "no-main",
        "no procedure named `main`",
        "",
    ),
    row(
        Code::Undeclared,
        Kind::WellFormed,
        3,
        "undeclared",
        "a variable that is not declared",
        "R-BND (`vars_in`, `lt(x, n)`)",
    ),
    row(
        Code::SelfUpdate,
        Kind::WellFormed,
        4,
        "self-update",
        "`x op= e` with `x` in `e`",
        "R-CHK (`occurs`)",
    ),
    row(
        Code::SelfSwap,
        Kind::WellFormed,
        5,
        "self-swap",
        "`x <=> x`",
        "R-SWAP, R-CHK",
    ),
    row(
        Code::UnknownProcedure,
        Kind::WellFormed,
        6,
        "unknown-procedure",
        "`call p` or `uncall p` with no procedure `p` in the table (also `main`)",
        "R-WF (`lt(p, np)`)",
    ),
    row(
        Code::Shadow,
        Kind::WellFormed,
        7,
        "shadow",
        "`local x`, `for x`, or a procedure parameter `x` that has the name of a declared variable, array, const, struct, a parameter of the procedure, or a local of an enclosing `local` or `for`: each local and parameter must be new in its scope",
        "",
    ),
    row(
        Code::UnmatchedDelocal,
        Kind::WellFormed,
        8,
        "unmatched-delocal",
        "`local x = e do b delocal y = d` with `y` not `x`: the `delocal` must uncompute the word its `local` made",
        "",
    ),
    row(
        Code::IndexWrite,
        Kind::WellFormed,
        9,
        "index-write",
        "a statement in the body of `for i` writes `i` (an update, a swap, a memory access, a park, a wake or a burn of it): the loop owns its index",
        "R-LOOP",
    ),
    row(
        Code::ForBounds,
        Kind::WellFormed,
        10,
        "for-bounds",
        "`for i = lo to hi` with `lo` above `hi`: the bounds are constants and the loop runs `hi - lo + 1` times, at least once",
        "R-LOOP",
    ),
    row(
        Code::WrongArity,
        Kind::WellFormed,
        11,
        "wrong-arity",
        "`call p` or `uncall p` whose argument count does not match `p`'s parameters, or `main` declared with parameters",
        "R-CALL",
    ),
    row(
        Code::AliasedArgument,
        Kind::WellFormed,
        12,
        "aliased-argument",
        "a `call` or `uncall` passes the same variable, array, struct, or overlapping struct/field twice, or passes a declared global variable, array, or struct/field referenced in the callee (L2 strict disjoint aliasing)",
        "L2, R-CHK",
    ),
    row(
        Code::ParamRecursion,
        Kind::WellFormed,
        13,
        "param-recursion",
        "a parameterized procedure calls or uncalls itself, directly or through other procedures: parameterized procedures are specialized per call site and cannot be recursive",
        "R-CALL",
    ),
    row(
        Code::ArraySize,
        Kind::WellFormed,
        14,
        "array-size",
        "`array a[N]` with `N = 0`, declared arrays whose combined length passes `2^32 - 1`, or an array argument whose length does not match the parameter's",
        "R-MEM",
    ),
    row(
        Code::RawMemoryMix,
        Kind::WellFormed,
        15,
        "raw-memory-mix",
        "raw `m[e]` in a program that declares an `array`: declared arrays own the data memory exclusively",
        "R-MEM",
    ),
    row(
        Code::ArrayKind,
        Kind::WellFormed,
        16,
        "array-kind",
        "an array used where a scalar variable is expected, or a non-array indexed or passed where an array is expected",
        "R-BND",
    ),
    row(
        Code::InvalidConst,
        Kind::WellFormed,
        17,
        "invalid-const",
        "a non-const name where a compile-time `const` word is required (`const`, `array` size, `for` bound, shift amount), or a `const` written or passed where a mutable variable is expected",
        "R-BND",
    ),
    row(
        Code::UnknownStruct,
        Kind::WellFormed,
        18,
        "unknown-struct",
        "`struct T x` naming a struct type `T` that is not defined",
        "R-BND",
    ),
    row(
        Code::UnknownField,
        Kind::WellFormed,
        19,
        "unknown-field",
        "`s.f` where struct `s`'s type has no field `f`",
        "R-BND",
    ),
    row(
        Code::StructKind,
        Kind::WellFormed,
        20,
        "struct-kind",
        "a struct used where a scalar variable is expected, a non-struct accessed with `.f`, or a struct argument whose kind or struct type does not match the parameter",
        "R-BND",
    ),
    row(
        Code::ContractScope,
        Kind::WellFormed,
        21,
        "contract-scope",
        "a `requires` or `ensures` clause names a word that is neither a parameter of its procedure nor a declared variable, struct field or `const` (a local of the body, or no declaration at all), or a procedure with parameters has a contract that names a declared variable, struct or array (a call may pass it as an argument; L2 checks arguments against the body only): a contract speaks only of the procedure's interface",
        "R-BND",
    ),
    row(
        Code::ContractEffect,
        Kind::WellFormed,
        22,
        "contract-effect",
        "a contract clause written as a statement: an update `x op= e`, a swap `x <=> y`, or `x = e`; a clause is a pure condition that is proved and never run (write `x == e` for an equality)",
        "",
    ),
    row(
        Code::MisplacedOld,
        Kind::WellFormed,
        23,
        "misplaced-old",
        "`old(x)` or `old(a[e])` outside an `ensures` clause (in a `requires` clause or a statement), or `old` of a `const`: only a postcondition has an entry state to read, and a `const` has no state",
        "",
    ),
    row(
        Code::MemoryRead,
        Kind::WellFormed,
        24,
        "memory-read",
        "`m[e]` or an array element `a[e]` read as a value in a statement's expression: only a contract clause reads a data-memory word as a value; a statement moves one with `x <=> m[e]`, `x ^= m[e]`, `x <=> a[e]` or `x ^= a[e]`",
        "R-EXCH, R-MXOR",
    ),
    row(
        Code::Import,
        Kind::WellFormed,
        25,
        "import",
        "an `import \"path.rc\"` whose path is empty, non-relative or unreadable, forms an import cycle, exceeds the 256-module limit, or is parsed without a source file path",
        "",
    ),
    row(
        Code::ParkedAccess,
        Kind::Charge,
        1,
        "parked-access",
        "a statement reads or writes a variable that is parked there: an update, a swap, `<=> m[e]` or `^= m[e]` (the variable or its address), `burn`, an `if` condition or exit assertion, or a loop entry assertion or exit condition; the run would stop with `SParked`",
        "R-PARK (design point 5), R-EXCH, R-MXOR, R-BURN",
    ),
    row(
        Code::WakeLive,
        Kind::Charge,
        2,
        "wake-live",
        "`wake x` or `wakez x` where `x` is live; the run would stop with `SParked`",
        "R-PARK",
    ),
    row(
        Code::WakeMode,
        Kind::Charge,
        3,
        "wake-mode",
        "`wake x` where `x` is parked NullZero, or `wakez x` where it is parked at the peak; the run would stop with `SParked`",
        "R-PARK",
    ),
    row(
        Code::ParkParked,
        Kind::Charge,
        4,
        "park-parked",
        "`park x` or `parkz x` where `x` is already parked; the run would stop with `SParked`",
        "R-PARK",
    ),
    row(
        Code::JoinFlags,
        Kind::Charge,
        5,
        "join-flags",
        "the two arms of an `if` leave a variable with different park flags, so the flags after `fi` depend on the arm",
        "R-IF, R-PARK",
    ),
    row(
        Code::LoopFlags,
        Kind::Charge,
        6,
        "loop-flags",
        "a loop's body and return part change a variable's park flag, so its top has other flags on a return than on entry",
        "R-LOOP, R-PARK",
    ),
    row(
        Code::CallFlags,
        Kind::Charge,
        7,
        "call-flags",
        "`call p` or `uncall p` where a variable's park flag is not the one `p` (or its inverse) needs at its start; or a recursive procedure whose flag summary does not settle",
        "R-CALL, R-UNCALL, R-PARK",
    ),
    row(
        Code::EndParked,
        Kind::Charge,
        8,
        "end-parked",
        "`main` ends with a parked variable: a run starts and ends with every variable live (a run line's store has no flags), so a backward run would meet it live",
        "R-PARK",
    ),
    row(
        Code::StatementEvents,
        Kind::Energy,
        1,
        "statement-events",
        "a note, not an error: one statement's worst-case events (`recant_mir::cost`'s classes), a call's with its callee's; `recant cost` reports one per statement, the blame an optimizing agent works against",
        "",
    ),
    row(
        Code::Unbounded,
        Kind::Energy,
        2,
        "unbounded",
        "a procedure has no worst case: a loop with no proven bound, a cycle of calls, a worst case past 2^64 - 1 events, or a call of such a procedure; a note, but an error for an entry point with a budget (config/energy.budgets), which cannot be shown within it",
        "",
    ),
    row(
        Code::OverBudget,
        Kind::Energy,
        3,
        "over-budget",
        "an entry point's worst case is over its budget in config/energy.budgets: the statement or call that takes the count over, with the count, the budget and the worst case; the program does not build",
        "",
    ),
    row(
        Code::ThermodynamicLoss,
        Kind::Energy,
        4,
        "thermodynamic-loss",
        "a procedure under `#[deny(thermodynamic_loss)]` (or every procedure, with `recant analyze --deny-thermodynamic-loss`) is Tier B on a measured run: its highest multiplier M over every eta, E_cell and D of the parameter set is below 1, so it loses energy against CMOS on the whole calibrated range; the diagnostic names its M range, its breakeven eta*, the set, and its erasure and most costly source lines",
        "",
    ),
    row(
        Code::TooMany,
        Kind::Limit,
        1,
        "too-many",
        "more than 100 diagnostics: the first 99 are reported, then this one, and reading stops",
        "",
    ),
];

#[rustfmt::skip]
const fn row(code: Code, kind: Kind, number: u16, name: &'static str, meaning: &'static str, rule: &'static str) -> CodeInfo {
    CodeInfo { code, kind, number, name, meaning, rule }
}

// every code has its row (TooMany is the last code)
const _: () = assert!(CODES.len() == Code::TooMany as usize + 1);

impl Code {
    /// The code's row of [`CODES`].
    pub const fn info(self) -> &'static CodeInfo {
        &CODES[self as usize]
    }

    /// The code's stable identifier, `R-<tag>-<number>`.
    pub fn id(self) -> String {
        let i = self.info();
        format!("R-{}-{:03}", i.kind.tag(), i.number)
    }

    /// The code's short name.
    pub const fn name(self) -> &'static str {
        self.info().name
    }

    /// The code's family.
    pub const fn kind(self) -> Kind {
        self.info().kind
    }
}

/// One diagnostic. Every diagnostic is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// What kind.
    pub code: Code,
    /// Where: the token found, the name, or the point (the end of the
    /// input, the start of the file).
    pub span: Span,
    /// The explanation.
    pub message: String,
    /// For a syntax error, what could have come there (terminals quoted,
    /// token classes by production name), sorted; otherwise empty.
    pub expected: Vec<String>,
}

impl Diagnostic {
    pub(crate) fn new(code: Code, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            code,
            span,
            message: message.into(),
            expected: Vec::new(),
        }
    }
}

/// Without the source there is no line or column: the bytes, the code and
/// the message (`crate::render` has the line and column).
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = self.code;
        write!(
            f,
            "{}: {} {}: {}",
            self.span,
            c.id(),
            c.name(),
            self.message
        )
    }
}

/// Bound `ds` to [`MAX_DIAGNOSTICS`]: when there are more, or when the
/// reading `stopped` at the bound, the first `MAX_DIAGNOSTICS - 1` and a
/// [`Code::TooMany`] at the first one left out.
pub fn bound(mut ds: Vec<Diagnostic>, stopped: bool) -> Vec<Diagnostic> {
    if ds.len() <= MAX_DIAGNOSTICS && !stopped {
        return ds;
    }
    let at = ds
        .get(MAX_DIAGNOSTICS - 1)
        .or(ds.last())
        .map_or(0, |d| d.span.start);
    ds.truncate(MAX_DIAGNOSTICS - 1);
    ds.push(Diagnostic::new(
        Code::TooMany,
        Span::point(at),
        format!("more than {MAX_DIAGNOSTICS} diagnostics; reading stops here"),
    ));
    ds
}

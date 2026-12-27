//! Diagnostics: a stable code, a span and a message. [`CODES`] is the one
//! table of the codes: the identifiers (`R-SYN-001`), the names, the
//! meanings and the core rules all come from it, and so does
//! spec/lang/DIAGNOSTICS.md (`scripts/generate/all.sh` runs
//! `recant-codes`). `recant_syntax::render` writes diagnostics for people and as
//! JSON.

use crate::span::Span;
use std::collections::HashSet;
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
    /// An `if` that omits its `fi` exit assertion modifies a variable read by
    /// its entry condition, directly or through a called procedure (R-IF).
    IfConditionWrite,
    /// A value, operand, literal, shift count, or call argument does not match
    /// the required scalar or array element type, signedness, or bit width.
    TypeMismatch,
    /// A `with` whose setup cannot be uncomputed automatically (Law L6): the
    /// setup burns, parks, wakes or crosses an I/O horizon, directly or
    /// through a call, or the body writes a word, field, array or memory the
    /// setup reads or writes.
    WithUncompute,
    #[doc = "Invalid enum definition."]
    EnumDefinition,
    #[doc = "An invalid or non-exhaustive match."]
    MatchPattern,
    /// A secret decides control flow: an `if` condition or `fi` assertion, a
    /// loop's `from` assertion or `until` condition, or an `assert` (Law L8).
    SecretControl,
    /// A secret is a memory address: `m[e]`, `a[e]` or `s.a[e]` (Law L8).
    SecretAddress,
    /// A secret meets an operation whose power depends on it: `burn` of a
    /// secret word, or a rotation by a secret amount (Law L8).
    SecretOperation,
    /// A secret flows into a public word outside `declassify(...)`, or a call
    /// argument's secrecy is not its parameter's (Law L8).
    SecretFlow,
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
    #[doc = "An edition declaration names an unsupported edition."]
    UnknownEdition,
    #[doc = "A write through a shared borrow, or a mismatched explicit borrow mode."]
    BorrowMutation,
    #[doc = "Overlapping accesses with at least one exclusive borrow."]
    BorrowConflict,
    #[doc = "A cross-module reference to a non-pub item in a module that declares pub items."]
    PrivateItem,
    #[doc = "A procedure uses a capability omitted from its needs clause."]
    UndeclaredCapability,
    #[doc = "A procedure may trigger a trap domain omitted from its fails clause."]
    UndeclaredTrap,
    #[doc = "An unknown or duplicate effect token or clause in needs or fails."]
    UnknownEffect,
    #[doc = "Wrong generic argument count or kind, or unresolved type parameter."]
    GenericArity,
    #[doc = "Cyclic generic type definition or monomorphization depth/instance limit exceeded."]
    GenericRecursion,
    #[doc = "A concrete type does not satisfy a required trait bound."]
    GenericBound,
    #[doc = "A trait name or trait member does not exist in scope."]
    UnknownTrait,
    #[doc = "A trait implementation omits a required item or defines an unknown trait item."]
    MissingTraitItem,
    #[doc = "A trait implementation item does not match the trait's signature, type, or effects."]
    TraitMismatch,
    #[doc = "Duplicate or overlapping trait implementations for the same trait and type."]
    DuplicateTraitImpl,
    /// Spatial declarations and transfers require edition 2028.
    SpatialEditionRequired,
    /// A channel endpoint names an undeclared region.
    UnknownRegion,
    /// Invalid channel type, capacity, endpoints, architecture or link.
    InvalidChannelSpec,
    /// A channel endpoint has more than one owner or is used from the wrong region.
    ChannelEndpointAliasing,
    /// A procedure accesses state owned by another region.
    CrossRegionAccess,
    /// A channel transfer violates exclusive ownership, secrecy or setup isolation.
    ChannelOwnershipViolation,
    /// The schedule can block, exceed capacity or leave undrained channel data.
    ChannelImbalance,
    /// A channel commit lacks its explicit horizon capability.
    ChannelHorizonRequired,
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
    /// The constant-power check of the secrets (`R-SEC`, Law L8, #1071;
    /// `crate::secret`).
    Secret,
    /// The park-flag check on R-MIR, slice 1 of the charge check (`R-CHG`,
    /// #11; `recant_mir::park`).
    Charge,
    /// The worst-case event counts and the entry-point budgets (`R-NRG`,
    /// #390; `recant_mir::cost`, reported by recant-cli).
    Energy,
    /// The bound on the number of diagnostics (`R-LIM`).
    Limit,
    #[doc = "The edition declaration check (R-EDT)."]
    Edition,
    #[doc = "The module visibility check (R-VIS)."]
    Visibility,
    #[doc = "The capability and failure effect check (R-EFF)."]
    Effect,
    #[doc = "The compile-time generic monomorphization check (R-GEN)."]
    Generic,
    #[doc = "The static trait declaration and implementation check (R-TRT)."]
    Trait,
    /// Spatial ownership and channel linearity (Law L13).
    Spatial,
}

impl Kind {
    /// The middle part of the code identifiers of the family.
    pub const fn tag(self) -> &'static str {
        match self {
            Kind::Lexical => "LEX",
            Kind::Syntax => "SYN",
            Kind::WellFormed => "WF",
            Kind::Secret => "SEC",
            Kind::Charge => "CHG",
            Kind::Energy => "NRG",
            Kind::Limit => "LIM",
            Kind::Edition => "EDT",
            Kind::Visibility => "VIS",
            Kind::Effect => "EFF",
            Kind::Generic => "GEN",
            Kind::Trait => "TRT",
            Kind::Spatial => "SPT",
        }
    }

    /// The family's name, as the code table writes it.
    pub const fn title(self) -> &'static str {
        match self {
            Kind::Lexical => "lexical",
            Kind::Syntax => "syntax",
            Kind::WellFormed => "well-formedness",
            Kind::Secret => "secret",
            Kind::Charge => "charge",
            Kind::Energy => "energy",
            Kind::Limit => "limit",
            Kind::Edition => "edition",
            Kind::Visibility => "visibility",
            Kind::Effect => "effect",
            Kind::Generic => "generic",
            Kind::Trait => "trait",
            Kind::Spatial => "spatial",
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
pub const CODES: &[CodeInfo] = crate::diag_codes::TABLE;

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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
    #[doc = "Create a diagnostic without expected terminals."]
    pub fn new(code: Code, span: Span, message: impl Into<String>) -> Self {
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

/// `ds` in source order, each diagnostic once ([`unique`]).
pub fn sorted_unique(mut ds: Vec<Diagnostic>) -> Vec<Diagnostic> {
    ds.sort_by_key(|d| d.span.start);
    unique(ds)
}

/// `ds` in their order, each diagnostic once: a `with` setup is read once
/// but stands twice in the lowered program (as itself and as its inverse,
/// `recant_syntax::with_invert`), so a check after the reading can find the same
/// fault at the same span twice.
pub fn unique(mut ds: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if ds.len() <= 1 {
        return ds;
    }
    let keep: Vec<bool> = {
        let mut seen = HashSet::with_capacity(ds.len());
        ds.iter().map(|d| seen.insert(d)).collect()
    };
    let mut keep = keep.into_iter();
    ds.retain(|_| keep.next().unwrap_or(false));
    ds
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(code: Code, start: usize, msg: &str, expected: &[&str]) -> Diagnostic {
        Diagnostic {
            code,
            span: Span::new(start, start + 1),
            message: msg.to_string(),
            expected: expected.iter().copied().map(String::from).collect(),
        }
    }

    #[test]
    fn unique_preserves_first_seen_order_and_distinguishes_all_fields() {
        assert!(unique(Vec::new()).is_empty());
        let a = mk(Code::Syntax, 10, "bad", &["x", "y"]);
        assert_eq!(unique(vec![a.clone()]), std::slice::from_ref(&a));

        let b = mk(Code::Undeclared, 10, "bad", &["x", "y"]);
        let c = mk(Code::Syntax, 20, "bad", &["x", "y"]);
        let d = mk(Code::Syntax, 10, "other", &["x", "y"]);
        let e = mk(Code::Syntax, 10, "bad", &["x"]);

        let input = vec![
            a.clone(),
            b.clone(),
            a.clone(),
            c.clone(),
            b.clone(),
            d.clone(),
            e.clone(),
            c.clone(),
            d.clone(),
        ];
        assert_eq!(unique(input), [a, b, c, d, e]);
    }

    #[test]
    fn sorted_unique_sorts_by_span_start_and_deduplicates() {
        let late = mk(Code::Syntax, 30, "late", &[]);
        let early = mk(Code::Undeclared, 5, "early", &[]);
        let mid = mk(Code::Duplicate, 12, "mid", &[]);
        let got = sorted_unique(vec![
            late.clone(),
            early.clone(),
            late.clone(),
            mid.clone(),
            early.clone(),
        ]);
        assert_eq!(got, [early, mid, late]);
    }
}

#![doc = "The built-in laws L1 to L13 and their diagnostics."]
#![doc = "Each entry in [`LAWS`] records its enforcement status, passes and codes from"]
#![doc = "[`recant_ast::diag::CODES`]. [`laws_json`] supplies the generated law table"]
#![doc = "and [`laws_of`] supplies the law identifiers in each diagnostic."]

use crate::render::string;
use recant_ast::diag::Code;

/// How far a law is enforced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every program is checked for it.
    Enforced,
    /// Some of it is checked; the summary says what is not.
    Partial,
    /// Nothing checks it yet.
    Planned,
}

impl Status {
    /// The status as laws.json writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Enforced => "enforced",
            Status::Partial => "partial",
            Status::Planned => "planned",
        }
    }
}

/// One law.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Law {
    /// `L1` .. `L13`.
    pub id: &'static str,
    /// Its name.
    pub name: &'static str,
    /// How far it is enforced.
    pub status: Status,
    /// What is enforced, and what is not.
    pub summary: &'static str,
    /// The passes that enforce it (crate paths).
    pub enforced_by: &'static [&'static str],
    /// The codes that report a break of it.
    pub codes: &'static [Code],
}

/// The static check of the syntax tree (`R-LEX`, `R-SYN`, `R-WF`).
pub const BY_CHECK: &str = "recant_syntax::check";
#[doc = "The static capability and trap-domain effect check (R-EFF)."]
pub const BY_EFFECTS: &str = "recant_syntax::effects";
#[doc = "The compile-time generic monomorphization pass (R-GEN)."]
pub const BY_GENERICS: &str = "recant_syntax::type_generics";
#[doc = "The static trait declaration and impl check (R-TRT)."]
pub const BY_TRAITS: &str = "recant_syntax::traits";
#[doc = "The module edition check (R-EDT)."]
pub const BY_EDITION: &str = "recant_syntax::edition";
/// The spatial ownership and schedule check.
pub const BY_SPATIAL: &str = "recant_syntax::spatial";
/// The park-flag check on R-MIR (`R-CHG`).
pub const BY_PARK: &str = "recant_mir::park";
/// The worst-case event counts (`R-NRG`).
pub const BY_COST: &str = "recant_mir::cost";
/// The entry-point budgets (`R-NRG-002`, `R-NRG-003`).
pub const BY_BUDGET: &str = "recant_cli::energy_budget";
/// The thermodynamic-loss gate of `#[deny(thermodynamic_loss)]`
/// (`R-NRG-004`, #52).
pub const BY_DENY: &str = "recant_cli::analyze_deny";
/// The `spec` certificate of a procedure's contract (live Z3).
pub const BY_SPEC: &str = "recant_smt::spec_cert";

/// The laws, in order.
pub const LAWS: &[Law] = &[
    Law {
        id: "L1",
        name: "Reversibility",
        status: Status::Enforced,
        summary: "every statement has an inverse: an update does not read its own word, a swap names two words, an `if` and a loop carry exit assertions, a `delocal` uncomputes its `local`, and `uncall` runs a procedure backward; a run whose assertion fails stops with a defined reason",
        enforced_by: &[BY_CHECK, "recant_mir::wf"],
        codes: &[
            Code::SelfUpdate,
            Code::SelfSwap,
            Code::UnmatchedDelocal,
            Code::IndexWrite,
            Code::IfConditionWrite,
            Code::MatchPattern,
        ],
    },
    Law {
        id: "L2",
        name: "Linear charge",
        status: Status::Enforced,
        summary: "each word has one owner: live places may have overlapping shared read-only borrows or one exclusive borrow; a parked word must be woken in its parking mode before use, memory words move by swap or XOR, and erasure is only burn",
        enforced_by: &[BY_CHECK, BY_PARK],
        codes: &[
            Code::AliasedArgument,
            Code::MemoryRead,
            Code::ParkedAccess,
            Code::WakeLive,
            Code::WakeMode,
            Code::ParkParked,
            Code::JoinFlags,
            Code::LoopFlags,
            Code::CallFlags,
            Code::EndParked,
            Code::BorrowMutation,
            Code::BorrowConflict,
        ],
    },
    Law {
        id: "L3",
        name: "No undefined behavior",
        status: Status::Partial,
        summary: "every operation has a defined result or a defined stop (core.bend `exec`), and names, kinds, arities and constants are checked statically; that a procedure never stops is proved only for a procedure with a contract or an annotated `from` loop (`recant check --prove`; with `invariant` and `decreases` clauses on each loop, for every input)",
        enforced_by: &[BY_CHECK, BY_EFFECTS, BY_GENERICS, BY_TRAITS, BY_SPEC],
        codes: &[
            Code::Undeclared,
            Code::UnknownProcedure,
            Code::WrongArity,
            Code::ArraySize,
            Code::RawMemoryMix,
            Code::ArrayKind,
            Code::InvalidConst,
            Code::UnknownStruct,
            Code::UnknownField,
            Code::StructKind,
            Code::EnumDefinition,
            Code::Import,
            Code::TypeMismatch,
            Code::UndeclaredTrap,
            Code::GenericArity,
            Code::GenericBound,
            Code::UnknownTrait,
            Code::MissingTraitItem,
            Code::TraitMismatch,
            Code::DuplicateTraitImpl,
        ],
    },
    Law {
        id: "L4",
        name: "No hidden energy",
        status: Status::Enforced,
        summary: "every operation that costs energy (burn, fan-out, park, memory, control, and the `in_exch`, `in_end` and `out_commit` I/O horizons) is a statement in the source, with no overloading, exception or implicit conversion; `recant cost` gives each statement's events",
        enforced_by: &["recant_syntax::grammar", BY_EFFECTS, BY_COST],
        codes: &[
            Code::StatementEvents,
            Code::TypeMismatch,
            Code::UndeclaredCapability,
        ],
    },
    Law {
        id: "L5",
        name: "Cost soundness",
        status: Status::Partial,
        summary: "each procedure's worst-case event counts are inferred from the R-MIR with no run, and an entry point over its budget (config/energy.budgets, or its own `#[budget(CLASS <= N, ...)]` attribute, checked by recant check, cost, build and harness at every specialization) is refused; a procedure under `#[deny(thermodynamic_loss)]` that is Tier B on a measured run is refused; the attojoule figures are labelled by the parameter set: the default `stage2-10MHz` is CALIBRATED gate-closed (#23, PR #995) with its [I] inputs listed, `stage2-1MHz` stays UNCALIBRATED gate-open",
        enforced_by: &[BY_COST, BY_BUDGET, BY_DENY],
        codes: &[Code::Unbounded, Code::OverBudget, Code::ThermodynamicLoss],
    },
    Law {
        id: "L6",
        name: "Safe automatic uncomputation",
        status: Status::Enforced,
        summary: "`with s do b end` runs the setup `s`, the body `b`, then the exact structural inverse of `s`, which the compiler synthesizes, with each `let x = e` of the setup a scoped temporary that is zero again at `end`; the setup holds no `burn`, `park`, `wake` or I/O horizon (directly or through a call), and the body writes no variable, temporary, struct field, array or memory word that the setup reads or writes (Bennett disjointness)",
        enforced_by: &[BY_CHECK],
        codes: &[Code::WithUncompute],
    },
    Law {
        id: "L7",
        name: "Clean ancilla, bounded garbage",
        status: Status::Enforced,
        summary: "every ancilla is a `local` whose `delocal` names the same word and the value that uncomputes it, asserted at scope exit (a run that leaves garbage stops with SAssert); each local is new in its scope, so a procedure's ancilla storage is its static slot count",
        enforced_by: &[BY_CHECK, "core.bend exec"],
        codes: &[Code::Shadow, Code::UnmatchedDelocal],
    },
    Law {
        id: "L8",
        name: "Constant power",
        status: Status::Enforced,
        summary: "a `secret` word (a declared variable, array, struct field or whole struct, parameter, `local` or `let`) never decides control flow, never addresses memory, is never burned or used as a rotation or shift amount, and never flows into a public word, directly or through a call (argument secrecy matches each parameter's, leaf by leaf), except through the explicit `declassify(e)`; so a program's statements, addresses and erasures are the same for every secret, and its power trace with them",
        enforced_by: &[BY_CHECK],
        codes: &[
            Code::SecretControl,
            Code::SecretAddress,
            Code::SecretOperation,
            Code::SecretFlow,
        ],
    },
    Law {
        id: "L9",
        name: "Hardware fidelity",
        status: Status::Partial,
        summary: "words are 32-bit and modular as on PISA-T, with no floating point; the backend certificates prove compiled programs against the R-MIR and recant-emu runs PISA-T bit for bit, but not every program's build is certified",
        enforced_by: &[
            "recant_syntax::lexer",
            "recant_smt::backend_cert",
            "recant_emu",
        ],
        codes: &[Code::BadLiteral],
    },
    Law {
        id: "L10",
        name: "Termination and bounded resources",
        status: Status::Partial,
        summary: "a `for` loop has constant bounds and owns its index, a procedure with a fixed-size array parameter does not recurse, a recursion stops when its frames pass 64 words, the cost inference names every loop with no proven bound, and a contract proof shows its run ends within its fuel; a `from` loop with `invariant` and `decreases` clauses is proved to end for every input (its measure falls on each return, so at most 2^32 returns) by `recant check --prove`; an unannotated `from` loop's termination is not proved, and a run is bounded by fuel",
        enforced_by: &[BY_CHECK, BY_GENERICS, BY_COST, BY_SPEC],
        codes: &[
            Code::IndexWrite,
            Code::ForBounds,
            Code::ParamRecursion,
            Code::Unbounded,
            Code::GenericRecursion,
        ],
    },
    Law {
        id: "L11",
        name: "Semantic preservation",
        status: Status::Partial,
        summary: "the lowering, backend, rewrite, lift, cgen, and netlist certificates are proved by the pinned Z3 (core proofs recorded in certs.lock), and `--opt-pebble`/`--opt-park`/`--opt-sched` certify rewrites live with Z3; edition-2027 elaboration does not emit certificates yet",
        enforced_by: &[
            "recant_smt (certs.lock)",
            "recant_smt::cgen_cert",
            "recant_smt::netlist_cert",
            "recant_smt::sched_cert",
        ],
        codes: &[],
    },
    Law {
        id: "L12",
        name: "Edition stability",
        status: Status::Enforced,
        summary: "each module may declare edition \"2026\", \"2027\", or \"2028\" and defaults to \"2026\" when omitted; an unsupported edition is rejected with R-EDT-001; diagnostic codes are permanent and their numbers are never reused",
        enforced_by: &[BY_EDITION],
        codes: &[Code::UnknownEdition],
    },
    Law {
        id: "L13",
        name: "Spatial & channel linearity",
        status: Status::Enforced,
        summary: "edition 2028 regions own their state and communicate through typed bounded channels with one producer and one consumer. Transfers move public words exclusively, the schedule respects capacity and drains every channel, and commit requires an explicit Horizon capability",
        enforced_by: &[BY_SPATIAL],
        codes: &[
            Code::SpatialEditionRequired,
            Code::UnknownRegion,
            Code::InvalidChannelSpec,
            Code::ChannelEndpointAliasing,
            Code::CrossRegionAccess,
            Code::ChannelOwnershipViolation,
            Code::ChannelImbalance,
            Code::ChannelHorizonRequired,
        ],
    },
];

/// The laws that list `code`, in order.
pub fn laws_of(code: Code) -> Vec<&'static str> {
    (LAWS.iter())
        .filter(|l| l.codes.contains(&code))
        .map(|l| l.id)
        .collect()
}

/// The laws one of `passes` enforces, in order: what a run of those
/// passes checks.
pub fn checked_by(passes: &[&str]) -> Vec<&'static str> {
    (LAWS.iter())
        .filter(|l| l.enforced_by.iter().any(|b| passes.contains(b)))
        .map(|l| l.id)
        .collect()
}

/// A JSON array of strings, on one line.
pub fn strings(items: &[&str]) -> String {
    let s: Vec<String> = items.iter().map(|i| string(i)).collect();
    format!("[{}]", s.join(","))
}

/// One law as a JSON object, on one line.
fn law_json(l: &Law) -> String {
    let codes: Vec<String> = l.codes.iter().map(|c| c.id()).collect();
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    format!(
        "{{\"id\":{},\"name\":{},\"status\":{},\"summary\":{},\"enforced_by\":{},\"codes\":{}}}",
        string(l.id),
        string(l.name),
        string(l.status.as_str()),
        string(l.summary),
        strings(l.enforced_by),
        strings(&codes)
    )
}

/// spec/lang/laws.json: the laws as one JSON object, a law per line.
pub fn laws_json() -> String {
    let laws: Vec<String> = LAWS
        .iter()
        .map(|l| format!("    {}", law_json(l)))
        .collect();
    format!(
        "{{\n  \"generated_from\": \"crates/recant-syntax/src/laws.rs\",\n  \"generator\": \"recant-codes --laws\",\n  \"laws\": [\n{}\n  ]\n}}\n",
        laws.join(",\n")
    )
}

/// The laws for people: a line per law, then its summary.
pub fn laws_table() -> String {
    let mut o = String::new();
    for l in LAWS {
        let codes: Vec<String> = l.codes.iter().map(|c| c.id()).collect();
        o += &format!("{:<4} {:<9} {}\n", l.id, l.status.as_str(), l.name);
        o += &format!("     {}\n", l.summary);
        if !l.enforced_by.is_empty() {
            o += &format!("     enforced by: {}\n", l.enforced_by.join(", "));
        }
        if !codes.is_empty() {
            o += &format!("     codes: {}\n", codes.join(", "));
        }
    }
    o
}

#![doc = "Extended Recant diagnostic code table entries appended to `diag_codes::TABLE`."]

use crate::diag::{Code, CodeInfo, Kind};

#[rustfmt::skip]
const fn row(code: Code, kind: Kind, number: u16, name: &'static str, meaning: &'static str, rule: &'static str) -> CodeInfo {
    CodeInfo { code, kind, number, name, meaning, rule }
}

pub(crate) const EXTRA: &[CodeInfo] = &[
    row(
        Code::UnknownEdition,
        Kind::Edition,
        1,
        "unknown-edition",
        "the module declares an edition this compiler does not support",
        "",
    ),
    row(
        Code::BorrowMutation,
        Kind::Charge,
        9,
        "borrow-mutation",
        "a shared borrow is written or passed as an exclusive borrow, or an explicit argument borrow mode differs from its parameter",
        "R-CALL, R-UNCALL",
    ),
    row(
        Code::BorrowConflict,
        Kind::Charge,
        10,
        "borrow-conflict",
        "two accesses overlap in a call or uncall and at least one requires an exclusive borrow",
        "R-CALL, R-UNCALL",
    ),
    row(
        Code::PrivateItem,
        Kind::Visibility,
        1,
        "private-item",
        "a module declares `pub` items and this item is private to that module",
        "",
    ),
    row(
        Code::UndeclaredCapability,
        Kind::Effect,
        1,
        "undeclared-capability",
        "a procedure uses a capability (`Burn`, `Horizon`, `Memory`, or `Park`), directly or through a call, that is not listed in its `needs [...]` clause",
        "",
    ),
    row(
        Code::UndeclaredTrap,
        Kind::Effect,
        2,
        "undeclared-trap",
        "a procedure may trigger a trap domain (`Bounds`, `DivZero`, `Assert`, `Horizon`, or `Frame`), directly or through a call, that is not listed in its `fails [...]` clause",
        "",
    ),
    row(
        Code::UnknownEffect,
        Kind::Effect,
        3,
        "unknown-effect",
        "a `needs [...]` or `fails [...]` clause names an unknown or duplicate effect token or repeats a clause",
        "",
    ),
    row(
        Code::GenericArity,
        Kind::Generic,
        1,
        "generic-arity",
        "a generic type or function receives the wrong number or kind of type/const arguments, has conflicting inferred arguments, or leaves a generic parameter unresolved",
        "",
    ),
    row(
        Code::GenericRecursion,
        Kind::Generic,
        2,
        "generic-recursion",
        "a generic type definition is cyclic or compile-time monomorphization exceeds the deterministic depth or instance limit",
        "",
    ),
    row(
        Code::GenericBound,
        Kind::Generic,
        3,
        "generic-bound",
        "a concrete type argument does not implement a trait required by a generic parameter bound",
        "",
    ),
    row(
        Code::UnknownTrait,
        Kind::Trait,
        1,
        "unknown-trait",
        "a trait bound, trait implementation, or trait-qualified path names a trait or trait member that is not declared in scope",
        "",
    ),
    row(
        Code::MissingTraitItem,
        Kind::Trait,
        2,
        "missing-trait-item",
        "a `impl Trait for Type` block omits a required trait method or associated constant, or defines an item not declared by the trait",
        "",
    ),
    row(
        Code::TraitMismatch,
        Kind::Trait,
        3,
        "trait-mismatch",
        "a `impl Trait for Type` item's parameters, borrow mode, secrecy, type, return type, or `needs`/`fails` effects are incompatible with the trait declaration",
        "",
    ),
    row(
        Code::DuplicateTraitImpl,
        Kind::Trait,
        4,
        "duplicate-trait-impl",
        "two `impl Trait for Type` blocks implement the same trait for overlapping or identical concrete types",
        "",
    ),
];

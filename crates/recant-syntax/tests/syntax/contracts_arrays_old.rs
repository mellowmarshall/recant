//! Contract scope, effect, `old(...)`, memory, and array diagnostic checks.

use crate::cases::{At, expect, want};
use crate::contracts_core::{CHACHA, FIR, FIR_ARRAY, MIX, PID, POPCOUNT};
use recant_ast::contracts::Words;
use recant_ast::diag::Code;
use recant_syntax::contracts;

/// `old(a[k])` reads `a` and `k` at entry: after `k += 1` it is `a[0]`,
/// not `a[1]`; `a[k]` reads them at exit, and past the array it has no
/// word.
#[test]
fn old_reads_an_element_and_its_index_at_entry() {
    let src = "k\narray a[2]\n\nprocedure main\n  requires k == 0\n  ensures old(a[k]) == a[0]\n  ensures a[k] == 9\n  k += 1\n";
    let c = contracts::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let sub = c.subject(&c.contracts[0]).expect("a subject");
    let names = &sub.program.vars;
    let mem = [7, 9];
    let at = |words: &'static [u32]| Words {
        names,
        words,
        mem: &mem,
        arrays: &sub.arrays,
    };
    let entry = at(&[0]);
    let holds = |k: &'static [u32]| {
        (sub.clauses.iter())
            .map(|c| c.holds(&entry, &at(k)))
            .collect::<Vec<_>>()
    };
    assert_eq!(holds(&[1]), [Some(true), Some(true), Some(true)]);
    assert_eq!(holds(&[2]), [Some(true), Some(true), None]);
    assert_eq!(holds(&[0]), [Some(true), Some(true), Some(false)]);
}

#[test]
fn an_array_element_in_a_statement_is_refused() {
    expect(
        FIR_ARRAY,
        &[("y += sx * sh;", "y += x[i] * sh;")],
        &[want(
            Code::MemoryRead,
            At::Edit(0, 0, 14),
            "x[i]",
            "`a[e]` is not a value in a statement",
        )],
    );
}

#[test]
fn old_of_an_element_in_a_requires_clause_is_misplaced() {
    expect(
        FIR_ARRAY,
        &[("requires tap < 4", "requires old(x[tap]) < 4")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 12),
            "old(x[tap])",
            "entry state already",
        )],
    );
}

#[test]
fn an_element_of_a_scalar_or_undeclared_name_is_refused() {
    expect(
        FIR_ARRAY,
        &[("ensures tap == old(tap)", "ensures tap == y[0]")],
        &[want(
            Code::ArrayKind,
            At::Edit(0, 0, 18),
            "y",
            "is a scalar variable, not an array",
        )],
    );
    expect(
        FIR_ARRAY,
        &[("ensures tap == old(tap)", "ensures tap == q[0]")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 18),
            "q",
            "neither a parameter",
        )],
    );
}

/// A parameterized procedure's contract cannot read an element of a
/// declared array: a call may pass the array as an argument.
#[test]
fn a_declared_array_is_out_of_a_parameterized_contract() {
    expect(
        MIX,
        &[("ensures key == old(key)", "ensures key == a[0]")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 18),
            "a",
            "a call may pass it",
        )],
    );
}

#[test]
fn a_local_of_the_body_is_out_of_contract_scope() {
    expect(
        PID,
        &[("requires u_out == 0", "requires err == 0")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 12),
            "err",
            "only the procedure's interface",
        )],
    );
}

#[test]
fn an_undeclared_word_is_out_of_contract_scope() {
    expect(
        CHACHA,
        &[("old(a) + old(b)", "old(a) + old(e)")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 56),
            "e",
            "neither a parameter",
        )],
    );
}

#[test]
fn an_assignment_is_a_contract_effect() {
    expect(
        PID,
        &[("requires u_out == 0", "requires u_out = 0")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 12),
            "u_out = 0",
            "write `x == e`",
        )],
    );
}

#[test]
fn an_update_is_a_contract_effect() {
    expect(
        CHACHA,
        &[("c - d == old(c) + ((d >> 8 | d << 24) ^ a)", "c -= d")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 11),
            "c -= d",
            "never run",
        )],
    );
}

#[test]
fn a_swap_is_a_contract_effect() {
    expect(
        POPCOUNT,
        &[("ensures x == old(x)", "ensures x <=> c")],
        &[want(
            Code::ContractEffect,
            At::Edit(0, 0, 11),
            "x <=> c",
            "a swap would write",
        )],
    );
}

#[test]
fn old_in_a_requires_clause_is_misplaced() {
    expect(
        PID,
        &[("requires old_prev == 0", "requires old_prev == old(s.prev)")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 24),
            "old(s.prev)",
            "entry state already",
        )],
    );
}

#[test]
fn old_of_a_const_is_misplaced() {
    expect(
        PID,
        &[("!(s.integ >$ INTEG_MAX)", "!(s.integ >$ old(INTEG_MAX))")],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 24),
            "old(INTEG_MAX)",
            "no entry state",
        )],
    );
}

#[test]
fn old_in_a_statement_is_misplaced() {
    expect(
        CHACHA,
        &[(
            "a += b; d ^= a; d rotl= 16;",
            "a += old(b); d ^= a; d rotl= 16;",
        )],
        &[want(
            Code::MisplacedOld,
            At::Edit(0, 0, 8),
            "old(b)",
            "`old` in a statement",
        )],
    );
}

#[test]
fn a_memory_read_in_a_statement_is_refused() {
    expect(
        FIR,
        &[("y += t * (i + 1);", "y += m[i] * (i + 1);")],
        &[want(
            Code::MemoryRead,
            At::Edit(0, 0, 12),
            "m[i]",
            "not a value in a statement",
        )],
    );
}

#[test]
fn raw_memory_in_a_contract_of_a_program_with_arrays_is_refused() {
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == m[0]")],
        &[want(
            Code::RawMemoryMix,
            At::Edit(0, 0, 21),
            "m[0]",
            "declared arrays own",
        )],
    );
}

/// A parameterized procedure's contract cannot read a declared word: a
/// call could pass it as an argument (L2 checks the body only).
#[test]
fn a_declared_word_is_out_of_a_parameterized_contract() {
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == setpoint")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "setpoint",
            "a call may pass it",
        )],
    );
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == st.prev")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "st",
            "or a struct that holds it",
        )],
    );
    expect(
        PID,
        &[("ensures s.prev == y", "ensures s.prev == meas")],
        &[want(
            Code::ContractScope,
            At::Edit(0, 0, 21),
            "meas",
            "a call may pass it",
        )],
    );
}

#[test]
fn an_array_in_a_contract_is_not_a_word() {
    expect(
        "scoped/array_mix_proc.rc",
        &[("procedure main", "procedure main ensures tag == a")],
        &[want(
            Code::ArrayKind,
            At::Edit(0, 0, 31),
            "a",
            "is an array",
        )],
    );
}

//! `aes128::round` and `aes128::expand_key` in the real RV32IM IR of the
//! whole `recant-workloads` library (`key_gen_ir::ir`, #1031), their
//! one-line near misses and IR mutants. Shared between
//! `recant-lift/tests/lift/aes_round_expand.rs` and
//! `recant-smt/tests/certs/aes_round_expand.rs`.

use crate::key_gen_ir;

/// `aes128::<func>`'s symbol in `ir`.
pub fn sym(ir: &str, func: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "aes128", func)
}

/// A one-line edit of the real IR, the function both readers then read,
/// and the words both refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The function read.
    pub read: String,
    /// The words both refusals name.
    pub names: String,
}

/// `ir` with the one line of `aes128::<func>` that holds `needle` changed
/// from `from` to `to`.
pub fn edit(ir: &str, func: &str, needle: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, &sym(ir, func), needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// The near misses of the walk (#1031): a pointer iterator run past
/// `deref(176)`, a pointer into `%w` compared with one into `%key`
/// (#1025: two arrays), a fill past the array,
/// a run-time index, a store into a `readonly` parameter, a compare of
/// pointers the gate refuses, and a callee no function of the module.
/// Both readers refuse each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let (round, expand) = (sym(ir, "round"), sym(ir, "expand_key"));
    let nm = |what, func: &str, ir: String, names: &str| NearMiss {
        what,
        ir,
        read: if func == "round" {
            round.clone()
        } else {
            expand.clone()
        },
        names: names.to_string(),
    };
    let exit = "%_7.i.i = icmp ne i32 %iter3.sroa.0.0.add79, 176";
    let null = "%.not = icmp eq ptr %_0.sroa.0.0.i.i, null";
    let fill =
        "@llvm.memset.p0.i32(ptr noundef nonnull align 1 dereferenceable(176) %w, i8 0, i32 176";
    let index = "%17 = getelementptr [4 x i8], ptr %w, i32 %iter1.sroa.0.072";
    let add_key = "store i8 %121, ptr %state";
    let call = "%_34 = call noundef i8 @";
    vec![
        nm(
            "the round keys' iterator run to 192 bytes",
            "expand_key",
            edit(ir, "expand_key", exit, ("176", "192")),
            "an access of 4 bytes at offset 176 of `%w`, past its 176 bytes",
        ),
        nm(
            "a pointer into `%w` compared with `%key`, not `null`",
            "expand_key",
            edit(ir, "expand_key", null, ("null", "%key")),
            "a compare of pointers into two arrays `%w` and `%key`",
        ),
        nm(
            "`%w` filled for 180 bytes",
            "expand_key",
            edit(ir, "expand_key", fill, ("i32 176", "i32 180")),
            "an access of 180 bytes at offset 0 of `%w`, past its 176 bytes",
        ),
        nm(
            "a run-time index into `%w`",
            "expand_key",
            edit(ir, "expand_key", index, ("i32 %iter1.sroa.0.072", "i32 %5")),
            "a run-time index `%5` into `%w`",
        ),
        nm(
            "a store into the `readonly` round key",
            "round",
            edit(ir, "round", add_key, ("ptr %state", "ptr %round_key")),
            "a store into `%round_key`, which is `readonly`",
        ),
        nm(
            "`icmp ult ptr` against `null`",
            "expand_key",
            edit(ir, "expand_key", null, ("icmp eq ptr", "icmp ult ptr")),
            "a line of no allowed shape",
        ),
        nm(
            "a callee no function of the module",
            "expand_key",
            key_gen_ir::edit(ir, &expand, call, |l| {
                l.replacen(&sym(ir, "sbox"), "nosuch", 1)
            }),
            "the callee `@nosuch` is no function the module defines",
        ),
    ]
}

/// IR mutants that lift and compute another function, each with the
/// function it changes: the Rcon doubling's reduction `0x1b` as `0x1d`,
/// `last`'s branch arms exchanged, and one S-box call's argument another
/// byte.
pub fn mutants(ir: &str) -> Vec<(&'static str, &'static str, String)> {
    vec![
        (
            "rcon reduced by 0x1d",
            "expand_key",
            edit(ir, "expand_key", "%16 = xor i8 %15, 27", ("27", "29")),
        ),
        (
            "`last` arms exchanged",
            "round",
            edit(
                ir,
                "round",
                "br i1 %last,",
                ("label %bb4, label %bb5.i", "label %bb5.i, label %bb4"),
            ),
        ),
        (
            "an S-box call of the wrong byte",
            "round",
            edit(
                ir,
                "round",
                "%_10.1.i = tail call",
                ("%_11.1.i)", "%_11.i)"),
            ),
        ),
    ]
}

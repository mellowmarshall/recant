//! Whole `aes128::encrypt_block` in the real RV32IM IR of the whole
//! `recant-workloads` library (`key_gen_ir::ir`, #1025 S3): its one-line
//! near misses of the four forms S3 reads (an `i1` call argument, a
//! `select` arm `undef`, two pointers into one array compared, a copy of
//! caller bytes not read yet) and its IR mutants. Shared between
//! `recant-lift/tests/lift/aes_encrypt.rs` and
//! `recant-smt/tests/certs/aes_encrypt.rs`.

use crate::aes_round_expand_ir::{NearMiss, sym};
use crate::key_gen_ir;

/// `encrypt_block`'s symbol in `ir`.
pub fn encrypt(ir: &str) -> String {
    sym(ir, "encrypt_block")
}

/// The whole module `ir` with the one line of `encrypt_block` that holds
/// `needle` changed from `from` to `to` (`key_gen_ir::edit_whole`).
fn line(ir: &str, needle: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit_whole(ir, &encrypt(ir), needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// The loop's end test: a pointer into `%keys` compared with the end.
const END: &str = "%_6.i.i.i = icmp eq ptr %iter.sroa.0.0, %_6.i.i";
/// The `last` flag the loop passes `round`, `undef` once the loop ends.
const LAST: &str = "%_0.sroa.0.0.i3.pn.i = select i1 %.not.i.i, i1 undef, i1 %62";
/// The copy of the plaintext into the state.
const COPY: &str = "dereferenceable(16) %plaintext, i32 16, i1 false)";
/// The first round's call, `last` false.
const PEEL: &str = "dereferenceable(16) %_34.i.i.i.peel, i1 noundef zeroext false)";

/// The near misses of the four forms: both readers refuse each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let read = encrypt(ir);
    let nm = |what, ir: String, names: &str| NearMiss {
        what,
        ir,
        read: read.clone(),
        names: names.to_string(),
    };
    vec![
        nm(
            "a round key compared with the state, not the round keys' end",
            line(ir, END, (", %_6.i.i", ", %s")),
            "a compare of pointers into two arrays `%keys` and `%s`",
        ),
        nm(
            "the `last` flag `undef` on every round but the end",
            line(ir, LAST, ("i1 undef, i1 %62", "i1 %62, i1 undef")),
            "a use of `undef` (a `select` arm the walk picked)",
        ),
        nm(
            "the plaintext copied for 17 bytes",
            line(ir, COPY, ("i32 16, i1", "i32 17, i1")),
            "an access of 17 bytes at offset 0 of `%plaintext`, past its 16 bytes",
        ),
        nm(
            "the first round's `last` the integer 0",
            line(ir, PEEL, ("zeroext false)", "zeroext 0)")),
            "a call argument `i1 noundef zeroext 0`",
        ),
        nm(
            "`icmp ult` of two pointers into `%keys`",
            line(ir, END, ("icmp eq ptr", "icmp ult ptr")),
            "a pointer compare `icmp ult ptr %iter.sroa.0.0, %_6.i.i`, not `eq`/`ne`",
        ),
    ]
}

/// IR mutants of `encrypt_block` that lift and compute another function:
/// the first round run as the last (`last` true), the last flag one round
/// early, and the first AddRoundKey's byte 1 not keyed (C.1's key byte
/// 0 is 0).
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    let early = "%62 = icmp eq i32 %iter.sroa.10.0, 10";
    vec![
        (
            "the first round's `last` true",
            line(ir, PEEL, ("zeroext false)", "zeroext true)")),
        ),
        ("`last` on round 9", line(ir, early, (", 10", ", 9"))),
        (
            "the first AddRoundKey's byte 1 not keyed",
            line(ir, "%5 = xor i8 %4, %_9.1.i", ("%_9.1.i", "0")),
        ),
    ]
}

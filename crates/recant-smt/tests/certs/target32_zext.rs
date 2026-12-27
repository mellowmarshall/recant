//! The `zext` that is part of an access on RV32IM (#545), on the trusted
//! side. On RV32IM a table access is `%i = zext i8 %b to i32`, then
//! `getelementptr ..., i32 %i`. When every use of `%i` is an index of a
//! `getelementptr`, the checker reads the `zext` as part of the access
//! (`recant_smt::llvm_index_zext`), as the host's `zext` to `i64`: the
//! index is `%b`, and the bound lemma reads `%b`'s definition. So in the
//! workloads' `huffman::count_lengths` the index of `counts` is `%_10 =
//! and i8 %_11, 15`, bounded below the 16 words by its own reading, and
//! the special reading of a `zext` of a mask (#540) is gone. A `zext` with
//! another use stays an instruction, read on a free operand: below `2^8`,
//! so its bound lemma for the 16 words of `counts` is refuted, as the
//! lifter refuses it by its bound. The near misses (`target32_ir`) are
//! the lifter's. No solver but in the opt-in test.

use crate::grammar::symbol;
use crate::support::edit::edited;
use crate::target32::target32_ir::{self, BLOCK, COUNT_LENGTHS, KERNELS32};
use crate::target32_phi::deflate32;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::llvm_index_zext::part_of_access;
use recant_smt::llvm_ir::{self, Arg, Func, Kind};
use recant_smt::llvm_target::Target;
use recant_smt::{lift_load, lift_struct};

/// The checker's reading of `sym` in `ir`.
fn read(ir: &str, sym: &str) -> Func {
    llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("{e}"))
}

/// The run-time loads of `f`: each index, its width, and the operation
/// that defines it (`-` for none).
fn loads(f: &Func) -> Vec<(Arg, u32, String)> {
    let insts: Vec<_> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    let def = |idx: &Arg| {
        let Arg::Local(n) = idx else {
            return "-".to_string();
        };
        let d = insts.iter().find(|d| d.name.as_deref() == Some(n.as_str()));
        match d.map(|d| &d.kind) {
            Some(Kind::Cast { op, .. }) => op.clone(),
            Some(Kind::Bin { op, .. }) => op.clone(),
            Some(_) => "other".to_string(),
            None => "-".to_string(),
        }
    };
    insts
        .iter()
        .filter_map(|i| match &i.kind {
            Kind::Load { idx, from, .. } => Some((idx.clone(), *from, def(idx))),
            _ => None,
        })
        .collect()
}

/// The bound lemma of the first run-time load of `f`
/// (`lift_load::lemmas`), from the reading alone.
fn first_bound(f: &Func) -> Certificate {
    let load = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| matches!(i.kind, Kind::Load { .. }))
        .expect("a run-time load");
    let lemmas = lift_load::lemmas(f, load).unwrap_or_else(|e| panic!("{e}"));
    let mut bounds = lemmas.into_iter().filter(|c| c.name.ends_with(" bound"));
    let b = bounds.next().expect("a bound lemma");
    assert!(bounds.next().is_none(), "one bound lemma");
    b
}

/// `count_lengths` with the mask's constant 15 changed to 16: the index
/// may then be 16, one past the 16 words of `counts`.
fn mask16(ir: &str) -> String {
    edited(ir, COUNT_LENGTHS, "and i8 %_11, 15", "and i8 %_11, 16")
}

/// The lines of the function of `ir` whose `define` line holds `at`.
fn lines_of(ir: &str, at: &str) -> String {
    let start = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let body = ir.lines().skip(start + 1).take_while(|l| *l != "}");
    body.map(|l| format!("{l}\n")).collect()
}

/// The checker's refusal of `target32_ir::host_zext_i32` (#566: the
/// gate's name table).
const HOST_ZEXT_I32: &str =
    "a local name used at another type than its definition's: `%_5.i` is `i32`, used as `i64`";

/// `count_lengths` reads its index as the `and` (#545): each of the 16
/// loads of `counts` is at the `i8` value `and i8 %_11, 15`, and the
/// bound lemma reads that `and` on a free byte: the index is `b0 & 15`,
/// claimed below the 16 words of `counts`. With the mask 16 the lemma
/// reads `b0 & 16`.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_rv32im_count_lengths_index_is_its_mask() {
    let ir = deflate32();
    let sym = symbol(ir, COUNT_LENGTHS);
    let f = read(ir, &sym);
    let at = loads(&f);
    assert_eq!(at.len(), 16);
    assert!(at.iter().all(|(_, w, d)| *w == 8 && d == "and"), "{at:?}");
    let q = first_bound(&f).query;
    assert!(
        q.contains("load bound below 16 on its definition `and`\n"),
        "{q}"
    );
    assert!(q.contains("(bvand b0 (_ bv15 8))"), "{q}");
    let near = first_bound(&read(&mask16(ir), &sym)).query;
    assert!(near.contains("(bvand b0 (_ bv16 8))"), "{near}");
}

/// A `zext` with another use stays an instruction (#545), each near miss
/// a real line changed in one place. `count_lengths`' index with a second
/// use: its bound lemma reads the `zext` on a free byte (below `2^8`, no
/// mask), for 16 words. `update_block` as rustc wrote it: each index is
/// the `i8` `xor`, its lemma below the 256 words on that `xor`; with a
/// second use of its first `zext` (an `icmp`; a panic's argument) that
/// load's index is the `i32` word `%_6.i`, read on the `zext`, the other
/// 7 as before, and the structural certificate builds against the
/// lifter's lift. A `sext` index is read as before. The host's `zext` to
/// `i32` is refused as before. The rule is a 32-bit target's.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_a_zext_with_another_use_stays_an_instruction() {
    let ir = deflate32();
    let nm = target32_ir::count_lengths_second_use(ir);
    let f = read(&nm.ir, &symbol(ir, COUNT_LENGTHS));
    let at = loads(&f);
    assert!(at.iter().all(|(_, w, d)| *w == 32 && d == "zext"), "{at:?}");
    let q = first_bound(&f).query;
    assert!(
        q.contains("load bound below 16 on its definition `zext`\n"),
        "{q}"
    );
    assert!(!q.contains("bvand"), "{q}");
    let sym = symbol(KERNELS32, BLOCK);
    let f = read(KERNELS32, &sym);
    let at = loads(&f);
    assert_eq!(at.len(), 8);
    assert!(at.iter().all(|(_, w, d)| *w == 8 && d == "xor"), "{at:?}");
    let q = first_bound(&f).query;
    assert!(
        q.contains("load bound below 256 on its definition `xor`\n"),
        "{q}"
    );
    let body = lines_of(KERNELS32, BLOCK);
    let tail = "i8 %_7.narrow.i to i32";
    assert!(part_of_access(
        &body,
        Some("_6.i"),
        tail,
        Some(Target::Riscv32)
    ));
    assert!(!part_of_access(
        &body,
        Some("_6.i"),
        tail,
        Some(Target::X86_64)
    ));
    let uses = target32_ir::second_uses32();
    assert_eq!(uses.len(), 2);
    for (what, ir) in &uses {
        let f = read(ir, &sym);
        let at = loads(&f);
        assert_eq!(
            at[0],
            (Arg::Local("_6.i".into()), 32, "zext".into()),
            "{what}"
        );
        assert!(
            at[1..].iter().all(|(_, w, d)| *w == 8 && d == "xor"),
            "{what}"
        );
        let q = first_bound(&f).query;
        assert!(
            q.contains("load bound below 256 on its definition `zext`\n"),
            "{what}: {q}"
        );
        let body = lines_of(ir, BLOCK);
        assert!(
            !part_of_access(&body, Some("_6.i"), tail, Some(Target::Riscv32)),
            "{what}"
        );
        let lifted = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        lift_struct::certificate(&f, &lifted, "crc32::update_block")
            .unwrap_or_else(|e| panic!("{what}: {e}"));
    }
    let sext = target32_ir::sext_index32();
    let at = loads(&read(&sext.ir, &sym));
    assert_eq!(at[0], (Arg::Local("_6.i".into()), 32, "sext".into()));
    let host = target32_ir::host_zext_i32(crate::support::ir::ir_host());
    match llvm_ir::read(&host, &symbol(&host, BLOCK)) {
        Err(e) => assert!(e.contains(HOST_ZEXT_I32), "{e}"),
        Ok(_) => panic!("the host's `zext` to `i32` read"),
    }
}

/// The lemmas prove or are refuted as their bounds say: `count_lengths`'
/// as rustc wrote it proves; the mask 16 (the index 16), the second use
/// (an index up to 255 into 16 words) and `update_block`'s `sext` index
/// (up to `2^32 - 1` into 256 words) are refuted.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_rv32im_index_bound_lemmas_prove_or_are_refuted() {
    let z3 = crate::support::z3();
    let ir = deflate32();
    let sym = symbol(ir, COUNT_LENGTHS);
    let v = crate::support::prove(&z3, &first_bound(&read(ir, &sym))).expect("decided");
    println!("count_lengths: {:?} rlimit {}", v.outcome, v.rlimit);
    assert_eq!(v.outcome, Outcome::Proved);
    let near = [
        ("mask 16", mask16(ir), sym.clone()),
        (
            "second use",
            target32_ir::count_lengths_second_use(ir).ir,
            sym.clone(),
        ),
        (
            "sext index",
            target32_ir::sext_index32().ir,
            symbol(KERNELS32, BLOCK),
        ),
    ];
    for (what, ir, sym) in near {
        let v = crate::support::prove(&z3, &first_bound(&read(&ir, &sym))).expect("decided");
        println!("{what}: {:?} rlimit {}", v.outcome, v.rlimit);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
    }
}

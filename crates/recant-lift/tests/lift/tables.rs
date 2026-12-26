//! Run-time indexes and constant global tables (#361,
//! `recant_lift::memory`, `recant_lift::table`): a load at an index the
//! lifter bounds, and the workload suite's table-driven CRC-32 of an
//! 8-byte block (eight lookups in the constant global `crc32::TABLE`),
//! lifted, run with the table in the data memory on the R-MIR interpreter,
//! the backend and the emulator, forward and backward, against the
//! suite's golden model; and the near misses.

#[allow(dead_code)]
use crate::support;
use crate::tables_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::{FUEL, Wrapped};
use recant_lift::{Contract, Error, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use support::words;
use tables_ir::{
    NARROW_TAKEN, NOT_DEFINITIVE, global_def, global_ir, lookup_ir, narrow_ir, stored_ir,
};

use crate::arrays::native::crc32;

fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let src = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../recant-lift-kernels/src/arrays.rs"
        );
        support::ir::compile_crate_host(src, "arrays", 0)
    })
}

fn lifted(name: &str) -> Lifted {
    recant_lift::lift(ir(), name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn wrapped(l: &Lifted) -> &Wrapped {
    l.memory.as_ref().expect("a program with the data memory")
}

/// The data memory of `w` with the arrays' words `arrays` (each array's
/// words in parameter order, tables left out) and every table's words.
fn image(w: &Wrapped, arrays: &[&[u32]]) -> Vec<u32> {
    let mut mem = vec![0; w.msize() as usize];
    let params = w.memory.arrays.iter().filter(|a| a.init.is_none());
    for (a, ws) in params.zip(arrays) {
        assert_eq!(a.len() as usize, ws.len(), "{}", a.param);
        mem[a.base as usize..][..ws.len()].copy_from_slice(ws);
    }
    for (base, ws) in w.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    mem
}

/// The forward run of a function that stores nothing, from the integer
/// inputs `args` and the data memory `mem`, ends with the returned words
/// `rets`, the memory as it was and, under the copy contract, each touched
/// word in its input variable; the backward run gives the start back. On
/// the interpreter, the backend (`compile_mem`) and the emulator.
fn check(l: &Lifted, args: &[u32], mem: &[u32], rets: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let w = wrapped(l);
    assert!(w.memory.words.iter().all(|w| !w.stored));
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let mut end = start.clone();
    if l.contract == Contract::Copy {
        for (word, x) in w.memory.words.iter().zip(&w.inputs) {
            end[*x] = mem[w.memory.address(word) as usize];
        }
    }
    for (j, r) in rets.iter().enumerate() {
        end[l.outputs[j]] = *r;
    }
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
    (start, end)
}

/// The MXORs of the scalar program's `main` (the compute half's and the
/// uncompute half's), by their address expressions.
fn mxors(l: &Lifted) -> usize {
    crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Xor)
}

/// `t[i & 7]`: the index bounded by the mask; #683 forwards the single-return
/// read-only load directly into the output copy (1 MXOR total, 0 ancillas).
#[test]
fn a_masked_index_reads_the_array() {
    let l = lifted("arrays::lookup");
    let w = wrapped(&l);
    assert_eq!((w.msize(), w.memory.words.len()), (8, 0));
    assert_eq!(mxors(&l), 1);
    let ws = words(8 * 12, 361);
    for (t, i) in ws.chunks(8).zip(words(12, 7)) {
        check(&l, &[i], &image(w, &[t]), &[t[(i & 7) as usize]]);
    }
}

/// The kernel: the suite's table-driven CRC-32 of an 8-byte block. The
/// table is the constant global, laid out after the block's 8 words; the
/// scalar program is 8 MXORs each way (the block's words come in via the
/// inlined load moves). On the CRC catalogue's check input
/// ("123456789": the block "12345678", then the suite's bitwise byte
/// step for "9" and the final xor give 0xCBF43926), the pangram's first
/// block, and a sweep, the lifted block equals the golden model on all
/// three machines.
#[test]
fn crc32_table_block_lifts_and_matches_the_golden_model() {
    let l = lifted("arrays::crc32::update_block");
    let w = wrapped(&l);
    let tables = w.memory.tables();
    assert_eq!(tables.len(), 1);
    assert_eq!((tables[0].0, tables[0].1), (8, &crc32::TABLE[..]));
    assert_eq!(w.msize(), 8 + 256);
    assert_eq!(mxors(&l), 2 * 8);
    println!("update_block: {:?} {:?}", l.contract, l.stats);
    let mut blocks: Vec<(u32, [u8; 8])> =
        vec![(0xFFFF_FFFF, *b"12345678"), (0xFFFF_FFFF, *b"The quic")];
    let sweep = words(3 * 24, 3610);
    blocks.extend(sweep.chunks(3).map(|c| {
        let mut d = [0u8; 8];
        d[..4].copy_from_slice(&c[1].to_le_bytes());
        d[4..].copy_from_slice(&c[2].to_le_bytes());
        (c[0], d)
    }));
    for (k, (crc, data)) in blocks.iter().enumerate() {
        let want = crc32::update_block(*crc, data);
        let bytes: Vec<u32> = data.iter().map(|b| u32::from(*b)).collect();
        let mem = image(w, &[&bytes]);
        // the start memory's table is the suite's, word for word: the runs
        // below read only the entries the blocks index
        assert_eq!(
            &mem[8..],
            &crc32::TABLE[..],
            "the table in the start memory"
        );
        check(&l, &[*crc], &mem, &[want]);
        if k == 0 {
            assert_eq!(!crc32::update_byte(want, b'9'), 0xCBF4_3926);
        }
    }
}

fn hand_refused(ir: &str, want: &str) {
    match recant_lift::lift(ir, "f") {
        Err(Error::Unsupported { construct, .. }) => {
            assert!(construct.contains(want), "{want:?} not in {construct:?}")
        }
        Err(e) => panic!("{want:?}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{want:?}: lifted"),
    }
}

/// The near misses: an index bound one too large (`i & 8` may be 8, past
/// the 8 words), an unmasked index, a
/// run-time index into an array the function stores (`t[7]` stored after
/// `t[i & 7]` is read), a store into a constant global, a global that is
/// not `constant`, and one whose linkage or `externally_initialized`
/// makes its initializer not the one every run reads.
#[test]
fn near_misses_of_the_index_rules_are_refused() {
    assert!(recant_lift::lift(&lookup_ir(7), "f").is_ok());
    hand_refused(&lookup_ir(8), "that the lifter bounds at 8");
    hand_refused(
        &lookup_ir(7).replace("%m = and i32 %i, 7", "%m = or i32 %i, 0"),
        "that the lifter bounds at 4294967295",
    );
    hand_refused(&stored_ir(), "which the function stores");
    // since #509 a table's definition is one production (rustc's `[N x
    // i8] c"..."`, `private unnamed_addr` or `local_unnamed_addr`, a
    // `constant`): each reader's gate refuses any other definition line, and
    // a store into a global, before the table rules (a second line) see it
    let gated = "the definition of `@G`: a line of no allowed shape: `@G = ";
    hand_refused(
        &global_ir("@G = constant [32 x i8] zeroinitializer, align 4\n"),
        &format!("{gated}constant [32 x i8] zeroinitializer"),
    );
    let bytes = global_def("");
    assert!(recant_lift::lift(&global_ir(&bytes), "f").is_ok());
    hand_refused(
        &global_ir(&bytes.replace(" constant ", " global ")),
        &format!("{gated}private unnamed_addr global"),
    );
    for attr in NOT_DEFINITIVE {
        hand_refused(
            &global_ir(&global_def(attr)),
            &format!("{gated}{attr} constant"),
        );
    }
    let stores = global_ir(&bytes).replace(
        "  ret i32 %x",
        "  store i32 1, ptr @G, align 4\n  ret i32 %x",
    );
    hand_refused(
        &stores,
        "a line of no allowed shape: `store i32 1, ptr @G, align 4`",
    );
}

/// The kernel's program with the data memory on core.bend's `exec`
/// (Bend 2): the wrapped table CRC-32 block, the table in the data
/// memory, lowered by recant-syntax to core terms, run forward from each
/// start (then backward from its outcome) and backward from the golden
/// model's end, gives the same stores as the R-MIR interpreter, the
/// backend and the emulator (`check`). Run it with `cargo test -p
/// recant-lift --test tables -- --ignored core_bend`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn crc32_table_block_runs_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;
    let l = lifted("arrays::crc32::update_block");
    let w = wrapped(&l);
    let t = recant_ast::lower::lower(&w.program).expect("core terms");
    let mut execs = Vec::new();
    let mut want = Vec::new();
    for (crc, data) in [
        (0xFFFF_FFFF, *b"12345678"),
        (0x0BAD_F00D, *b"\x00\xffrecant"),
    ] {
        let bytes: Vec<u32> = data.iter().map(|b| u32::from(*b)).collect();
        let r = crc32::update_block(crc, &data);
        let (start, end) = check(&l, &[crc], &image(w, &[&bytes]), &[r]);
        let exec = |inverse, and_back, from: &[u32]| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse,
            and_back,
            fuel: FUEL,
            budget: 64,
            start: from.to_vec(),
            vars: t.vars,
        };
        execs.push(exec(false, true, &start));
        execs.push(exec(true, false, &end));
        want.push(vec![Outcome::Ok(end.clone()), Outcome::Ok(start.clone())]);
        want.push(vec![Outcome::Ok(start)]);
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-tables").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// Narrow and offset run-time loads (#368): each of [`NARROW_TAKEN`]
/// lifts as one MXOR each way at the element the pointer steps from, and
/// on a sweep equals the native reading on the three machines. The near
/// misses: the index bound one past the words left after the offset (a
/// byte from byte 1 below 32, a 16-bit word from byte 2 below 16), a step
/// that is not the load's width (a byte in steps of 4 bytes), and a
/// misaligned offset (a 16-bit word from byte 1).
#[test]
fn narrow_and_offset_loads_read_their_word() {
    for (ty, step, off, mask) in NARROW_TAKEN {
        let ir = narrow_ir(ty, step, off, mask);
        let l = recant_lift::lift(&ir, "f").unwrap_or_else(|e| panic!("{ty}: {e}"));
        let w = wrapped(&l);
        let size = ty[1..].parse::<u32>().expect("width") / 8;
        assert_eq!(w.msize(), 2 * 32 / size, "{ty}");
        assert_eq!(mxors(&l), 2, "{ty}");
        let mask_w = if size == 4 {
            u32::MAX
        } else {
            (1 << (8 * size)) - 1
        };
        let ws = words(2 * 32 / size as usize * 6, 368);
        for (k, (block, i)) in ws
            .chunks(2 * 32 / size as usize)
            .zip(words(6, 7))
            .enumerate()
        {
            let block: Vec<u32> = block.iter().map(|x| x & mask_w).collect();
            let (t, u) = block.split_at(32 / size as usize);
            let at = (off / size + (i & mask)) as usize;
            let want = t[at] ^ u[0];
            check(&l, &[i], &image(w, &[t, u]), &[want]);
            assert!(k < 6);
        }
    }
    hand_refused(&narrow_ir("i8", "i8", 1, 31), "bounds at 31");
    hand_refused(&narrow_ir("i16", "[2 x i8]", 2, 15), "bounds at 15");
    hand_refused(&narrow_ir("i8", "[4 x i8]", 0, 7), "in steps of 4 bytes");
    hand_refused(&narrow_ir("i16", "[2 x i8]", 1, 3), "misaligned");
}

/// Forwarded single-return read-only table loads (#683):
/// - A load returned alongside a later XOR of its index variable pins the
///   index against in-place mutation (`straight`), forwards to 1 MXOR, and
///   matches native forward and backward on all three machines.
/// - Returning the same load twice (`ret_hits == 2`) stays Bennett (2 MXORs).
/// - A load consumed by arithmetic before return stays Bennett (2 MXORs).
/// - A load from a written array (`shadow.is_some()`) is never forwarded.
#[test]
fn forwarded_return_load_rules_and_pins() {
    let layout = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";

    // Load `t[i & 7]`, then compute `i ^ 1` (which would mutate `i` in place
    // if `pin_pure_uses` did not pin `i` through `Term::Ret`), and return both.
    let pinned_ir = format!(
        "{layout}\ndefine {{ i32, i32 }} @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %j = xor i32 %i, 1\n  %r0 = insertvalue {{ i32, i32 }} poison, i32 %x, 0\n  %r1 = insertvalue {{ i32, i32 }} %r0, i32 %j, 1\n  ret {{ i32, i32 }} %r1\n}}\n"
    );
    let lp = recant_lift::lift(&pinned_ir, "f").expect("pinned lifts");
    assert_eq!(mxors(&lp), 1, "single-return load forwards with pinned idx");
    let wp = wrapped(&lp);
    let ws = words(8 * 6, 683);
    for (t, i) in ws.chunks(8).zip(words(6, 17)) {
        check(&lp, &[i], &image(wp, &[t]), &[t[(i & 7) as usize], i ^ 1]);
    }

    // Returning the same load twice (`ret_hits == 2`) stays Bennett (2 MXORs).
    let dup_ret_ir = format!(
        "{layout}\ndefine {{ i32, i32 }} @f(ptr noalias noundef readonly align 4 dereferenceable(32) %t, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %r0 = insertvalue {{ i32, i32 }} poison, i32 %x, 0\n  %r1 = insertvalue {{ i32, i32 }} %r0, i32 %x, 1\n  ret {{ i32, i32 }} %r1\n}}\n"
    );
    let ld = recant_lift::lift(&dup_ret_ir, "f").expect("dup ret lifts");
    assert_eq!(mxors(&ld), 2, "multi-return load stays Bennett");
    let wd = wrapped(&ld);
    for (t, i) in ws.chunks(8).zip(words(6, 19)) {
        let v = t[(i & 7) as usize];
        check(&ld, &[i], &image(wd, &[t]), &[v, v]);
    }

    // Load consumed by arithmetic before return stays Bennett (2 MXORs).
    let arith_ir = lookup_ir(7).replace("  ret i32 %x", "  %y = xor i32 %x, 1\n  ret i32 %y");
    let la = recant_lift::lift(&arith_ir, "f").expect("arith lifts");
    assert_eq!(mxors(&la), 2, "non-return load stays Bennett");

    // Load from a written array (run-time store creates a shadow) stays Bennett.
    let written_ir = format!(
        "{layout}\ndefine noundef i32 @f(ptr noalias noundef align 4 dereferenceable(32) %t, i32 noundef %i, i32 noundef %j) {{\nstart:\n  %mi = and i32 %i, 7\n  %ki = zext nneg i32 %mi to i64\n  %pi = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %ki\n  %x = load i32, ptr %pi, align 4\n  %mj = and i32 %j, 7\n  %kj = zext nneg i32 %mj to i64\n  %pj = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %kj\n  store i32 99, ptr %pj, align 4\n  ret i32 %x\n}}\n"
    );
    let lw = recant_lift::lift(&written_ir, "f").expect("written lifts");
    // 8 shadow copies + 2 MXORs (compute + uncompute) for `%x`, not 8 + 1.
    assert_eq!(mxors(&lw), 8 + 2, "written-array load is never forwarded");
}

/// #695: `Array::slot_len` pads constant global tables (`init.is_some() && len > 1`)
/// to the next power of two, spaces subsequent arrays/shadows, elides backend
/// bounds guards via `proven`, and preserves exact unpadded `bytes`/`init` and
/// execution semantics across forwarded, non-forwarded, multi-array, written-shadow,
/// and non-zero-offset loads.
#[test]
fn padded_const_table_elides_guards_and_spaces_layout() {
    use recant_lift::memory::{Array, Memory};

    let arr = |bytes: u32, width: u32, is_const: bool| Array {
        param: if is_const { "@G" } else { "p" }.into(),
        bytes,
        width,
        base: 0,
        init: is_const.then(|| vec![0; (bytes / (width / 8)).min(4) as usize]),
        shadow: None,
        history: None,
        slice: false,
    };
    assert_eq!(arr(0, 32, true).slot_len(), Some(0));
    assert_eq!(arr(4, 32, true).slot_len(), Some(1));
    assert_eq!(arr(8, 32, true).slot_len(), Some(2));
    assert_eq!(arr(12, 32, true).slot_len(), Some(4));
    assert_eq!(arr(16, 32, true).slot_len(), Some(4));
    assert_eq!(arr(20, 32, true).slot_len(), Some(8));
    assert_eq!(arr(2050, 16, true).slot_len(), Some(2048));
    assert_eq!(arr(16_384, 8, true).slot_len(), Some(16_384));
    // Tables above MAX_PAD_SLOTS (16,384) stay unpadded so they never cross MAX_BASE (32,767).
    assert_eq!(arr(16_385, 8, true).slot_len(), Some(16_385));
    assert_eq!(arr(12, 32, false).slot_len(), Some(3));
    assert_eq!(arr(2050, 16, false).slot_len(), Some(1025));
    // #773: a read-only slice pads up to MAX_SLICE_PAD_SLOTS (4,096).
    let sl = |words: u32| Array {
        param: "s".into(),
        bytes: words * 4,
        width: 32,
        base: 0,
        init: None,
        shadow: None,
        history: None,
        slice: true,
    };
    assert_eq!(Array::MAX_SLICE_PAD_SLOTS, 4_096);
    for (cap, slots) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 4),
        (9, 16),
        (43, 64),
        (4_096, 4_096),
        (4_097, 4_097),
        (8_192, 8_192),
    ] {
        assert_eq!(sl(cap).slot_len(), Some(slots), "slice cap {cap}");
        assert_eq!(sl(cap).len(), cap, "slice len stays exact at {cap}");
    }
    let overflow_mem = Memory {
        arrays: vec![arr(u32::MAX, 8, true), arr(1, 8, true)],
        words: Vec::new(),
    };
    assert_eq!(overflow_mem.checked_msize(), None);

    let layout64 = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";
    let layout32 = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"";
    let panic32 = "declare dso_local void @panic() unnamed_addr #0\nattributes #0 = { cold noinline noreturn nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\n";
    // 3-word constant table `[0x1111_1111, 0x0202_0202, 0x0303_0303]`.
    let g3 = "@G = private unnamed_addr constant [12 x i8] c\"\\11\\11\\11\\11\\02\\02\\02\\02\\03\\03\\03\\03\", align 4\n";
    let g3_vals = [0x1111_1111u32, 0x0202_0202, 0x0303_0303];
    // 5-word constant table `[1, 2, 3, 4, 5]`.
    let g5 = "@G5 = private unnamed_addr constant [20 x i8] c\"\\01\\00\\00\\00\\02\\00\\00\\00\\03\\00\\00\\00\\04\\00\\00\\00\\05\\00\\00\\00\", align 4\n";

    // 1. RV32IM entry-block panic guard `i < 3`: forwarded return load across all 3 indices.
    let rv32_fwd = format!(
        "{layout32}\n{g3}define dso_local noundef i32 @f(i32 noundef %i) unnamed_addr {{\nstart:\n  %ok = icmp ult i32 %i, 3\n  br i1 %ok, label %go, label %trap\ntrap:\n  tail call void @panic() #0\n  unreachable\ngo:\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i32 %i\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n{panic32}"
    );
    // 2. Non-forwarded load (`xor` after load, tests `walk.rs` `Op::Load` path).
    let rv32_nonfwd = rv32_fwd.replace("  ret i32 %x", "  %y = xor i32 %x, 5\n  ret i32 %y");
    for (tag, ir, xor_k) in [("fwd", &rv32_fwd, 0u32), ("nonfwd", &rv32_nonfwd, 5u32)] {
        let l = recant_lift::lift(ir, "f").unwrap_or_else(|e| panic!("{tag}: {e}"));
        let w = wrapped(&l);
        let a = &w.memory.arrays[0];
        assert_eq!(
            (a.bytes, a.len(), a.slot_len(), w.msize()),
            (12, 3, Some(4), 4),
            "{tag}"
        );
        assert_eq!(a.init.as_deref(), Some(&g3_vals[..]), "{tag}");
        let c = recant_mir::wf::check(&w.module).expect("checked");
        for inst in w.module.main.blocks.iter().flat_map(|b| &b.body) {
            if let recant_mir::ir::Instr::Mem { addr, .. } = inst {
                assert!(
                    recant_backend::flow::mem::proven(addr, w.msize()),
                    "{tag}: {addr:?} proven below msize 4"
                );
            }
        }
        let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
        assert!(b.stubs().is_empty(), "{tag}: no bounds-guard stubs");
        let guarded = b
            .steps
            .iter()
            .flat_map(|s| &s.insts)
            .filter(|i| i.rule.ends_with("-guarded"))
            .count();
        assert_eq!(guarded, 0, "{tag}: no guarded memory rules");
        for pad_word in [0u32, 0xdead_beef] {
            let mut mem = image(w, &[]);
            mem[3] = pad_word;
            for (idx, &val) in g3_vals.iter().enumerate() {
                check(&l, &[idx as u32], &mem, &[val ^ xor_k]);
            }
        }
    }

    // 3. Multi-array spacing: param `%t` (3 words, unpadded) + `@G` (3 -> 4) + `@G5` (5 -> 8).
    let multi_ir = format!(
        "{layout64}\n{g3}{g5}define noundef i32 @f(ptr noalias noundef readonly align 4 dereferenceable(12) %t, i32 noundef %i) {{\nstart:\n  %t0 = load i32, ptr %t, align 4\n  %m1 = and i32 %i, 2\n  %k1 = zext nneg i32 %m1 to i64\n  %p1 = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k1\n  %v1 = load i32, ptr %p1, align 4\n  %m2 = and i32 %i, 4\n  %k2 = zext nneg i32 %m2 to i64\n  %p2 = getelementptr inbounds nuw [4 x i8], ptr @G5, i64 %k2\n  %v2 = load i32, ptr %p2, align 4\n  %a = xor i32 %t0, %v1\n  %r = xor i32 %a, %v2\n  ret i32 %r\n}}\n"
    );
    let lm = recant_lift::lift(&multi_ir, "f").expect("multi lifts");
    let wm = wrapped(&lm);
    assert_eq!(wm.msize(), 3 + 4 + 8);
    assert_eq!(
        wm.memory
            .arrays
            .iter()
            .map(|a| (a.base, a.len(), a.slot_len()))
            .collect::<Vec<_>>(),
        vec![(0, 3, Some(3)), (3, 3, Some(4)), (7, 5, Some(8))]
    );
    let cm = recant_mir::wf::check(&wm.module).expect("checked");
    let bm = recant_backend::compile_mem(&cm, wm.msize()).expect("compiles");
    assert!(bm.stubs().is_empty(), "multi padded tables elide guards");
    for i in [0u32, 2, 4, 6] {
        let t = [0x10, 0x20, 0x30];
        let want = t[0] ^ g3_vals[(i & 2) as usize] ^ ((i & 4) + 1);
        check(&lm, &[i], &image(wm, &[&t]), &[want]);
    }

    // 4. Written array shadow placed after padded constant global table.
    let shadow_ir = format!(
        "{layout64}\n{g3}define void @f(ptr noalias noundef align 4 dereferenceable(16) %dst, i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 2\n  %k = zext nneg i32 %m to i64\n  %pg = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %v = load i32, ptr %pg, align 4\n  %j = and i32 %i, 3\n  %kj = zext nneg i32 %j to i64\n  %pd = getelementptr inbounds nuw [4 x i8], ptr %dst, i64 %kj\n  store i32 %v, ptr %pd, align 4\n  ret void\n}}\n"
    );
    let ls = recant_lift::lift(&shadow_ir, "f").expect("shadow+const lifts");
    let ws = wrapped(&ls);
    assert_eq!(ws.msize(), 4 + 4 + 4);
    assert_eq!(ws.memory.arrays[0].shadow, Some(8));
    assert_eq!(
        (
            ws.memory.arrays[1].base,
            ws.memory.arrays[1].len(),
            ws.memory.arrays[1].slot_len()
        ),
        (4, 3, Some(4))
    );
    let cs = recant_mir::wf::check(&ws.module).expect("checked");
    let bs = recant_backend::compile_mem(&cs, ws.msize()).expect("compiles");
    assert!(bs.stubs().is_empty(), "shadow + padded table elide guards");

    // 5. Non-zero offset (`k = 2`) into 5-entry constant table keeps remaining `len = 3` unmasked.
    let off_ir = format!(
        "{layout64}\n{g5}define noundef i32 @f(i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 2\n  %k = zext nneg i32 %m to i64\n  %b = getelementptr inbounds nuw i8, ptr @G5, i64 8\n  %p = getelementptr inbounds nuw [4 x i8], ptr %b, i64 %k\n  %v = load i32, ptr %p, align 4\n  ret i32 %v\n}}\n"
    );
    let lo = recant_lift::lift(&off_ir, "f").expect("offset lifts");
    let wo = wrapped(&lo);
    assert_eq!(wo.msize(), 8);
    let co = recant_mir::wf::check(&wo.module).expect("checked");
    let bo = recant_backend::compile_mem(&co, wo.msize()).expect("compiles");
    assert!(
        !bo.stubs().is_empty(),
        "non-zero offset remaining len 3 stays unmasked"
    );
    for i in [0u32, 2] {
        check(&lo, &[i], &image(wo, &[]), &[3 + (i & 2)]);
    }
}

/// #695 negative OOB refusal: even though a 3-entry constant global table pads
/// to `slot_len = 4`, accesses reaching index `3 == len` are still refused by
/// the lifter (`below the 3 words from there`).
#[test]
fn padded_const_table_refuses_oob_at_exact_len() {
    let layout64 = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"";
    let layout32 = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"";
    let panic32 = "declare dso_local void @panic() unnamed_addr #0\nattributes #0 = { cold noinline noreturn nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\n";
    let g3 = "@G = private unnamed_addr constant [12 x i8] c\"\\11\\11\\11\\11\\02\\02\\02\\02\\03\\03\\03\\03\", align 4\n";

    // Mask `& 3` allows index 3 (== len, < slot_len = 4): must be refused!
    let oob_mask = format!(
        "{layout64}\n{g3}define noundef i32 @f(i32 noundef %i) {{\nstart:\n  %m = and i32 %i, 3\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n"
    );
    hand_refused(&oob_mask, "below the 3 words from there");

    // RV32IM panic guard `icmp ult i32 %i, 4` allows index 3 (== len, < slot_len = 4): refused!
    let oob_guard = format!(
        "{layout32}\n{g3}define dso_local noundef i32 @f(i32 noundef %i) unnamed_addr {{\nstart:\n  %ok = icmp ult i32 %i, 4\n  br i1 %ok, label %go, label %trap\ntrap:\n  tail call void @panic() #0\n  unreachable\ngo:\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i32 %i\n  %x = load i32, ptr %p, align 4\n  ret i32 %x\n}}\n{panic32}"
    );
    hand_refused(&oob_guard, "below the 3 words from there");
}

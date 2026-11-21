//! Run-time indexes and constant global tables (#361,
//! `recant_lift::memory`, `recant_lift::table`): a load at an index the
//! lifter bounds, and the workload suite's table-driven CRC-32 of an
//! 8-byte block (eight lookups in the constant global `crc32::TABLE`),
//! lifted, run with the table in the data memory on the R-MIR interpreter,
//! the backend and the emulator, forward and backward, against the
//! suite's golden model; and the near misses.

#[allow(dead_code)] // the first fixture's helpers serve kernels.rs
mod support;
#[path = "support/tables_ir.rs"]
mod tables_ir;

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

#[path = "../../recant-workloads/src/crc32.rs"]
#[allow(dead_code)]
mod crc32;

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
    let text = recant_syntax::print::print(&l.program);
    text.matches("^= m[").count()
}

/// `t[i & 7]`: the index bounded by the mask, one MXOR each way.
#[test]
fn a_masked_index_reads_the_array() {
    let l = lifted("arrays::lookup");
    let w = wrapped(&l);
    assert_eq!((w.msize(), w.memory.words.len()), (8, 0));
    assert_eq!(mxors(&l), 2);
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
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn crc32_table_block_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome;
    let l = lifted("arrays::crc32::update_block");
    let w = wrapped(&l);
    let t = recant_syntax::lower::lower(&w.program).expect("core terms");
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
    let core = include_str!("../../../spec/core/core.bend");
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

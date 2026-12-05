//! The second target (#511) on the lifter's side: the fixture crates'
//! RV32IM IR (`recant-lift-kernels/ir32`, rustc's, committed under a
//! marker line by `recant-ir32`) lifts with the existing forms, the
//! readers taking each width that follows from the
//! pointer from the module's target (`recant_lift::target`). The host's
//! lifts of the same crates are pinned by the other tests; here the RV32IM
//! lifts are pinned, with each function whose verdict differs from the
//! host's named with its reason, and the near misses of the target lines
//! and of each production alternative RV32IM added are refused by name
//! (`tests/support/target32_ir.rs`, which recant-smt's twin reads too).

use crate::ir;
use crate::target32_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Contract;
use recant_lift::index_zext::part_of_access;
use recant_lift::llvm::{Op, Operand};
use recant_lift::target::Target;
use recant_lift::wrap::FUEL;
use recant_lift::{Error, lift, lift_with};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::huffman;
use recant_workloads::inflate::LENGTH_BASE;
use target32_ir::{
    BLOCK, COUNT_LENGTHS, KERNELS32, LENGTH_INDEX, OTHERS32, near_misses32, near_misses64,
};

/// The symbol of the function whose `define` line holds `at`.
fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// The lift of `sym`, each slice the lifter names placed at capacity 8
/// (as the scan does), or the refusal.
fn lifted(ir: &str, sym: &str) -> Result<Vec<String>, String> {
    let mut slices: Vec<String> = Vec::new();
    loop {
        let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
        let e = match lift_with(ir, sym, &caps) {
            Ok(_) => return Ok(slices),
            Err(e) => e.to_string(),
        };
        let named = e
            .split("a slice parameter `%")
            .nth(1)
            .and_then(|r| r.split_once("` of run-time length"))
            .map(|(n, _)| n.to_string());
        match named {
            Some(n) if !slices.contains(&n) => slices.push(n),
            _ => return Err(e),
        }
    }
}

/// The functions of `ir` that lift, each lifted from a module of its own
/// (`target32_ir::small_modules`, the scan's).
fn lifts(ir: &str) -> usize {
    let smalls = target32_ir::small_modules(ir);
    smalls.iter().filter(|(s, m)| lifted(m, s).is_ok()).count()
}

/// The kernels fixture's RV32IM IR: 41 of its 80 functions lift (including
/// `q16::{add,sub,mul,narrow}` #1193, `q16::{sqrt_round,sqrt}` #1211 and
/// `q16::div` #1224; the host: 33 of 76), and each that lifts on one
/// target only, with its reason.
#[test]
fn the_rv32im_kernels_lift_with_the_existing_forms() {
    assert_eq!(lifts(KERNELS32), 41);
    // the slices are placed, the tables and the local arrays read
    let slices = lifted(KERNELS32, &symbol(KERNELS32, "5crc328checksum("));
    assert_eq!(slices, Ok(vec!["data.0".to_string()]));
    for at in [target32_ir::BLOCK, target32_ir::STATE, target32_ir::POT] {
        assert_eq!(
            lifted(KERNELS32, &symbol(KERNELS32, at)),
            Ok(vec![]),
            "{at}"
        );
    }
    // lifts on RV32IM only: its `usize` result is an `i32` there
    let size = "TrustedRandomAccessNoCoerce4size";
    assert_eq!(lifted(KERNELS32, &symbol(KERNELS32, size)), Ok(vec![]));
    // lifts on both: LLVM splits RV32IM's `srem i64` into `sdiv`, `mul`
    // and `sub`, and the two-word form takes `sub i64` (#536)
    let wrap = lifted(KERNELS32, &symbol(KERNELS32, "3q1610wrap_angle("));
    assert_eq!(wrap, Ok(vec![]));
}

/// The suite's, gaps' and outputs' RV32IM IR: 61, 14 and 4 functions lift,
/// as on the host. #477's pointer-iterator form lifts on RV32IM (#536):
/// its offsets are 32-bit words there.
#[test]
fn the_rv32im_suite_gaps_and_outputs_lift_with_the_existing_forms() {
    let counts: Vec<(&str, usize)> = OTHERS32.iter().map(|(n, ir)| (*n, lifts(ir))).collect();
    assert_eq!(counts, [("suite", 61), ("gaps", 14), ("outputs", 4)]);
    let suite = OTHERS32[0].1;
    for at in [target32_ir::UPDATE, target32_ir::CHECKSUM] {
        let slices = lifted(suite, &symbol(suite, at));
        assert_eq!(slices, Ok(vec!["data.0".to_string()]), "{at}");
    }
}

/// The near misses of #477's form on RV32IM (#536): each refused by name,
/// with `%data.0` placed; the function as rustc wrote it lifts.
#[test]
fn near_misses_of_the_32_bit_pointer_form_are_refused() {
    let suite = OTHERS32[0].1;
    let caps = [("data.0", 8)];
    let sym = symbol(suite, target32_ir::UPDATE);
    assert!(lift_with(suite, &sym, &caps).is_ok(), "as rustc wrote it");
    let misses = target32_ir::near_misses_ptr32();
    assert_eq!(misses.len(), 3);
    for nm in misses {
        match lift_with(&nm.ir, &sym, &caps) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e @ Error::Unsupported { .. }) => {
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what)
            }
            Err(e) => panic!("{}: {e}", nm.what),
        }
    }
}

/// The near misses of `sub i64` in the two-word form on RV32IM (#536):
/// each refused by the two-word reading by name (`lift` then gives the
/// 32-bit reading's refusal, as for every near miss of the form);
/// `wrap_angle` as rustc wrote it reads and lifts.
#[test]
fn near_misses_of_the_two_word_sub_are_refused() {
    let sym = symbol(KERNELS32, target32_ir::WRAP);
    assert!(
        recant_lift::two64::read(KERNELS32, &sym).is_ok(),
        "as rustc wrote it"
    );
    assert!(lift(KERNELS32, &sym).is_ok(), "as rustc wrote it");
    let misses = target32_ir::near_misses_sub32();
    assert_eq!(misses.len(), 3);
    for nm in misses {
        match recant_lift::two64::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    }
}

/// Each committed fixture starts with its generated-file marker (PLAYBOOK
/// §4, #533): an LLVM comment that names the crate's root (a file of the
/// repository) and the generator, then rustc's own first line.
#[test]
fn the_rv32im_fixtures_carry_their_generation_marker() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (name, ir) in [("kernels", KERNELS32)].into_iter().chain(OTHERS32) {
        let mut lines = ir.lines();
        let marker = lines.next().expect("a first line");
        let root = marker
            .strip_prefix("; GENERATED from ")
            .and_then(|m| m.strip_suffix(" by crates/recant-lift (recant-ir32); do not edit"))
            .unwrap_or_else(|| panic!("{name}: no marker: `{marker}`"));
        assert!(repo.join(root).is_file(), "{name}: `{root}` is not a file");
        let rustc = lines.next().expect("a second line");
        assert!(
            rustc.starts_with(&format!("; ModuleID = '{name}.")),
            "{name}: `{rustc}`"
        );
    }
}

/// The near misses of the target lines and of each production alternative
/// the 32-bit target added, on RV32IM's IR and on the host's: each refused
/// by name; the functions as rustc wrote them lift.
#[test]
fn near_misses_of_the_second_target_are_refused() {
    let host = ir::ir_host();
    let ats = [target32_ir::BYTE, target32_ir::STATE, target32_ir::POT];
    for (ir, at) in ats.iter().flat_map(|at| [(KERNELS32, *at), (host, *at)]) {
        assert!(lift(ir, &symbol(ir, at)).is_ok(), "{at} as rustc wrote it");
    }
    let misses32 = near_misses32();
    assert_eq!(misses32.len(), 14);
    let misses64 = near_misses64(host);
    assert_eq!(misses64.len(), 5);
    for (ir, nm) in misses32
        .iter()
        .map(|nm| (KERNELS32, nm))
        .chain(misses64.iter().map(|nm| (host, nm)))
    {
        match lift(&nm.ir, &symbol(ir, nm.at)) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e @ Error::Unsupported { .. }) => {
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what)
            }
            Err(e) => panic!("{}: {e}", nm.what),
        }
    }
}

/// The workloads' modules that `deflate::length_index` needs as a crate
/// of their own (`target32_ir::deflate_crate`), compiled now for RV32IM
/// (#539; 0.4 s of rustc).
fn deflate32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let src = std::path::Path::new(root)
            .canonicalize()
            .expect("the source");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("target32-deflate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        let text = target32_ir::deflate_crate(src.to_str().expect("utf8"));
        std::fs::write(&lib, text).expect("write the crate root");
        let target = "riscv32im-unknown-none-elf";
        let ir = ir::compile_crate_for(lib.to_str().expect("utf8"), "workloads", 0, target);
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

/// RV32IM's `deflate::length_index` in a module of its own.
fn length_index32() -> (String, String) {
    let sym = symbol(deflate32(), LENGTH_INDEX);
    let (_, m) = target32_ir::small_modules(deflate32())
        .into_iter()
        .find(|(s, _)| *s == sym)
        .expect("the function");
    (sym, m)
}

/// The workload's function (`deflate.rs`, private there): the last
/// length base at most `len`, and the extra value.
fn length_index(len: u16) -> (u32, u32) {
    let i = LENGTH_BASE
        .iter()
        .rposition(|&b| b <= len)
        .expect("len >= 3");
    (i as u32, u32::from(len - LENGTH_BASE[i]))
}

/// RV32IM's `deflate::length_index` lifts (#539): its index is `%.lcssa =
/// phi i32` of the 29 constants 0 to 28, which the lifter bounds at 28,
/// below the 29 `i16` words of the table `LENGTH_BASE`. The program runs
/// equal to the workload's function for every length 3 to 258, forward
/// and backward, on the R-MIR interpreter and on the backend's emulator.
/// (On the host the function returns `{ i64, i32 }`, which the gate
/// refuses.)
#[test]
fn the_rv32im_length_index_lifts_by_its_phi_of_constants() {
    let (sym, m) = length_index32();
    let l = lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
    let w = l.memory.as_ref().expect("the data memory");
    let mut base: Vec<u32> = LENGTH_BASE.iter().map(|b| u32::from(*b)).collect();
    assert_eq!(w.memory.tables(), vec![(0, &base[..])]);
    assert_eq!((w.msize(), l.outputs.len()), (32, 2));
    base.resize(w.msize() as usize, 0);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    assert!(b.stubs().is_empty(), "padded LENGTH_BASE elides guards");
    for len in 3..=258u16 {
        let (i, extra) = length_index(len);
        let mut start = w.store(&l, &[u32::from(len)]);
        start.extend_from_slice(&base);
        let mut end = start.clone();
        (end[l.outputs[0]], end[l.outputs[1]]) = (i, extra);
        assert_eq!(
            run(&c, Dir::Forward, FUEL, 64, &start),
            Ok(end.clone()),
            "{len}"
        );
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone()),
            "{len}"
        );
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "{len} {dir:?}"),
                o => panic!("{len} {dir:?}: {o:?}"),
            }
        }
    }
}

/// The near misses of the bound of a `phi` of constants (#539): one
/// incoming constant of `length_index`'s index changed, each refused by
/// name (`target32_ir::near_misses_phi32`, which the checker's test reads
/// too); the function as rustc wrote it lifts.
#[test]
fn near_misses_of_the_phi_of_constants_are_refused() {
    let (sym, m) = length_index32();
    assert!(lift(&m, &sym).is_ok(), "as rustc wrote it");
    let misses = target32_ir::near_misses_phi32(&m);
    assert_eq!(misses.len(), 2);
    for nm in misses {
        match lift(&nm.ir, &symbol(&nm.ir, nm.at)) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e @ Error::Unsupported { .. }) => {
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what)
            }
            Err(e) => panic!("{}: {e}", nm.what),
        }
    }
}

/// The arrays fixture's `huffman` module as a crate of its own
/// (`target32_ir::huffman_crate`), compiled now for RV32IM (#540).
fn huffman32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let src = std::path::Path::new(root)
            .canonicalize()
            .expect("the source");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("target32-huffman-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        let text = target32_ir::huffman_crate(src.to_str().expect("utf8"));
        std::fs::write(&lib, text).expect("write the crate root");
        let target = "riscv32im-unknown-none-elf";
        let ir = ir::compile_crate_for(lib.to_str().expect("utf8"), "arrays", 0, target);
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

/// RV32IM's `count_lengths` of `ir`, in a module of its own.
fn count_lengths32(ir: &str) -> (String, String) {
    let sym = symbol(ir, COUNT_LENGTHS);
    let (_, m) = target32_ir::small_modules(ir)
        .into_iter()
        .find(|(s, _)| *s == sym)
        .expect("the function");
    (sym, m)
}

/// The inputs: RFC 1951's fixed lengths (all 8), the lengths 0 to 15, all
/// 15 with counts near the top, and a sweep.
fn count_inputs() -> Vec<([u8; 16], [u16; 16])> {
    let mut v = vec![
        ([8; 16], [0; 16]),
        (core::array::from_fn(|i| i as u8), [0; 16]),
        ([15; 16], core::array::from_fn(|i| 0xfff0 + i as u16)),
    ];
    let mut x = 540u32;
    for _ in 0..4 {
        let mut next = || {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            x
        };
        let lengths = core::array::from_fn(|_| (next() >> 24) as u8);
        let counts = core::array::from_fn(|_| (next() >> 16) as u16);
        v.push((lengths, counts));
    }
    v
}

/// RV32IM's `count_lengths`, both copies (the workloads', in the crate of
/// `deflate32`; the arrays fixture's, `huffman32`), lifts by the trip
/// fold (#540): no loop is left (no unrolled statement, no header), and
/// the program has the host's shape: `lengths` and `counts` as 32 words
/// of data memory, `counts` written with its shadow at words 32 to 48,
/// 16 byte loads and 16 narrow read-modify-writes, no history word. On
/// each input the program equals the workload's function, forward and
/// backward, on the R-MIR interpreter and the backend's emulator.
#[test]
fn the_rv32im_count_lengths_lifts_by_the_trip_fold() {
    for ir in [deflate32(), huffman32()] {
        let (sym, m) = count_lengths32(ir);
        let l = lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
        assert!(l.unrolled.is_empty() && l.headers.is_empty(), "{sym}");
        assert_eq!(l.inputs, [[8; 16].as_slice(), &[16; 16]].concat());
        assert_eq!(l.contract, Contract::Copy);
        let w = l.memory.as_ref().expect("the data memory");
        assert_eq!(w.memory.arrays[1].shadow, Some(32));
        assert_eq!((w.msize(), w.memory.words.len()), (48, 32));

        assert_eq!(
            crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Exch),
            2 * (16 + 2 * 16)
        );
        assert_eq!(
            crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Xor),
            16
        );
        let history = recant_lift::walk::Role::History;
        assert_eq!(l.roles.iter().filter(|r| **r == history).count(), 0);
        for (lengths, counts) in count_inputs() {
            let mut want = counts;
            huffman::count_lengths(&lengths, &mut want);
            runs_as(&l, &lengths, &counts, &want);
        }
    }
}

/// The lift `l` of a `count_lengths` (copy contract) runs from `lengths`
/// and `counts` to `want` in `counts`, forward and backward, on the R-MIR
/// interpreter and on the backend's emulator.
fn runs_as(l: &recant_lift::Lifted, lengths: &[u8; 16], counts: &[u16; 16], want: &[u16; 16]) {
    let w = l.memory.as_ref().expect("the data memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let vars = w.module.vars.len();
    let mut mem: Vec<u32> = lengths.iter().map(|x| u32::from(*x)).collect();
    mem.extend(counts.iter().map(|x| u32::from(*x)));
    mem.extend((0..16).map(|i| 0x9e37_79b9u32.rotate_left(i)));
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem[..w.msize() as usize]);
    let mut end = start.clone();
    // each stored word, in word order, is the next word of `want`
    let mut stored = want.iter();
    for (word, x) in w.memory.words.iter().zip(&w.inputs) {
        let a = w.memory.address(word) as usize;
        end[*x] = start[vars + a];
        if word.stored {
            end[vars + a] = u32::from(*stored.next().expect("16 stored words"));
        }
    }
    assert!(stored.next().is_none(), "16 stored words");
    assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 1_000_000) {
            Outcome::Done(got) => assert_eq!(&got, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
}

/// The lifter's fold (`recant_lift::trip_fold`) of RV32IM's
/// `count_lengths`: one block, `start`, with 16 copies of the loop's 8
/// lines that are not control, the counter a constant in each
/// (`getelementptr ... %lengths, i32 j`), then the exit block's `ret`. With the exit compared with 15
/// the fold writes 15 copies, and the lifter reads 15 byte inputs. Each
/// near miss (`target32_ir::near_misses_fold32`, the checker's test reads
/// them too) is refused by name.
#[test]
fn the_trip_fold_writes_16_copies_and_refuses_its_near_misses() {
    let ir = deflate32();
    let folded = {
        let (h, b) = body_at(ir, COUNT_LENGTHS);
        recant_lift::trip_fold::fold(&h, &b)
    }
    .expect("folds")
    .expect("a loop");
    let text: Vec<&str> = folded.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(
        text.iter()
            .filter(|l| l.trim_start().starts_with("store "))
            .count(),
        16
    );
    assert_eq!(text.iter().filter(|l| l.contains(" = phi ")).count(), 0);
    for j in 0..16 {
        let gep = format!("ptr %lengths, i32 {j}");
        assert_eq!(
            text.iter().filter(|l| l.ends_with(&gep)).count(),
            1,
            "{gep}"
        );
    }
    // one block: `start`'s lines, the copies, then `bb6`'s `ret void`
    assert_eq!(text.iter().filter(|l| l.ends_with(':')).count(), 1);
    assert!(!text.iter().any(|l| l.trim_start().starts_with("br ")));
    assert_eq!(text[text.len() - 2..], ["  ret void", "}"]);
    assert!(text.contains(&"  %u15._0.i = add i16 %u15._14, 1"));
    let fifteen = target32_ir::exit_at_15(ir);
    let f15 = {
        let (h, b) = body_at(&fifteen, COUNT_LENGTHS);
        recant_lift::trip_fold::fold(&h, &b)
    }
    .expect("folds")
    .expect("a loop");
    let stores = f15
        .iter()
        .filter(|(_, l)| l.trim_start().starts_with("store "))
        .count();
    assert_eq!(stores, 15);
    let (sym, m15) = count_lengths32(&fifteen);
    let l15 = lift(&m15, &sym).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(l15.inputs, [[8; 15].as_slice(), &[16; 16]].concat());
    // the index of `counts` the counter: `counts[j] += 1` for each `j`
    let at_counter = target32_ir::counts_at_counter(ir);
    let (sym, m) = count_lengths32(&at_counter);
    let l = lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
    for (lengths, counts) in count_inputs() {
        let want = core::array::from_fn(|j| counts[j].wrapping_add(1));
        runs_as(&l, &lengths, &counts, &want);
    }
    let misses = target32_ir::near_misses_fold32(ir);
    assert_eq!(misses.len(), 5);
    for nm in misses {
        match lift(&nm.ir, &symbol(&nm.ir, nm.at)) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e @ Error::Unsupported { .. }) => {
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what)
            }
            Err(e) => panic!("{}: {e}", nm.what),
        }
    }
    // a loop with a constant trip count and no store is not folded
    let (h, b) = body_at(&target32_ir::no_store(ir), COUNT_LENGTHS);
    assert_eq!(recant_lift::trip_fold::fold(&h, &b), Ok(None));
    // a loop with no store, or one whose exit reads a parameter, is read
    // as before (`arrays::refused_loop_store`'s refusal is pinned by
    // tests/arrays.rs)
    for (_, m) in target32_ir::small_modules(KERNELS32) {
        let (h, b) = body_at(&m, "");
        assert_eq!(recant_lift::trip_fold::fold(&h, &b), Ok(None));
    }
}

/// The `define` line of the function of `ir` whose `define` line holds
/// `at`, and its lines after it, to its `}`, numbered as in `ir`.
fn body_at(ir: &str, at: &str) -> (String, Vec<(usize, String)>) {
    let lines: Vec<&str> = ir.lines().collect();
    let d = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let end = d
        + 2
        + lines[d + 1..]
            .iter()
            .position(|l| l.starts_with('}'))
            .expect("}");
    let body = (d + 2..).zip(lines[d + 1..end].iter().map(|l| l.to_string()));
    (lines[d].to_string(), body.collect())
}

/// The run-time loads of `sym` in `ir` as the lifter reads them: each
/// index operand and its width (#545), and the names of its `zext`s.
fn loads(ir: &str, sym: &str) -> (Vec<(String, u32)>, Vec<String>) {
    let f = recant_lift::parse::function(ir, sym).unwrap_or_else(|e| panic!("{e}"));
    let insts: Vec<_> = f.blocks.iter().flat_map(|b| &b.insts).collect();
    let at = insts.iter().filter_map(|i| match &i.op {
        Op::Load(_, _, Operand::Local(x)) => Some((x.clone(), i.arg_width)),
        _ => None,
    });
    let zexts = insts.iter().filter(|i| matches!(i.op, Op::Zext(_)));
    (at.collect(), zexts.map(|i| i.name.clone()).collect())
}

/// The lines of the function of `ir` whose `define` line holds `at`.
fn lines_of(ir: &str, at: &str) -> String {
    let (_, b) = body_at(ir, at);
    b.into_iter().map(|(_, l)| l + "\n").collect()
}

/// The statistics of a lift: LLVM instructions, ancillas, compute
/// statements, R-MIR instructions.
fn stats(ir: &str, sym: &str) -> [usize; 4] {
    let s = lift(ir, sym).unwrap_or_else(|e| panic!("{e}")).stats;
    [
        s.llvm_instructions,
        s.ancillas,
        s.compute,
        s.rmir_instructions,
    ]
}

/// RV32IM's `crc32::update_block` (#545): each of its 8 table indexes is
/// a `zext i8 ... to i32` whose only use is the table's `getelementptr`,
/// so the lifter reads it as part of the access, as the host's `zext` to
/// `i64`: each load's index is the `i8` value (bounded below `2^8`, the
/// table's 256 words), and no `zext` is left. The lift is the host's:
/// 72 LLVM instructions, 8 ancillas, 16 compute statements, 49 R-MIR
/// instructions (16 ancillas before #682 narrow XOR in place; 40, 40 and
/// 97 before #545). The rule is a 32-bit target's: on the host's lines it
/// never applies.
#[test]
fn the_rv32im_table_index_zext_is_part_of_the_access() {
    let sym = symbol(KERNELS32, BLOCK);
    let (at, zexts) = loads(KERNELS32, &sym);
    let want: Vec<(String, u32)> = (0..8)
        .map(|k| match k {
            0 => ("_7.narrow.i".to_string(), 8),
            k => (format!("_7.narrow.i.{k}"), 8),
        })
        .collect();
    assert_eq!((at, zexts), (want, Vec::new()));
    let host = ir::ir_host();
    assert_eq!(stats(KERNELS32, &sym), [72, 8, 16, 49]);
    assert_eq!(stats(host, &symbol(host, BLOCK)), [72, 8, 16, 49]);
    let body = lines_of(KERNELS32, BLOCK);
    assert!(part_of_access(&body, "_6.i", Target::Riscv32));
    assert!(!part_of_access(&body, "_6.i", Target::X86_64));
    let host_body = lines_of(host, BLOCK);
    assert!(host_body.contains("%_5.i = zext i8 %_7.narrow.i to i64"));
    assert!(!part_of_access(&host_body, "_5.i", Target::X86_64));
}

/// The lifter's refusal of `target32_ir::host_zext_i32` (#566: the gate's
/// name table).
const HOST_ZEXT_I32: &str =
    "a local name used at another type than its definition's: `%_5.i` is `i32`, used as `i64`";

/// The near misses of the `zext` that is part of an access (#545), each
/// a real line changed in one place (`target32_ir`): `update_block`'s
/// first `zext` with a second use (an `icmp`; a panic's argument) stays
/// an instruction, as before #545: the first load's index is the `i32`
/// word `%_6.i`, the other 7 the `i8` values. A `sext` index is read as
/// before (bounded by nothing, refused by name), and the host's `zext`
/// to `i32` is refused as before.
#[test]
fn near_misses_of_the_zext_in_an_access_keep_it_an_instruction() {
    let sym = symbol(KERNELS32, BLOCK);
    let uses = target32_ir::second_uses32();
    assert_eq!(uses.len(), 2);
    for (what, ir) in &uses {
        assert!(lift(ir, &sym).is_ok(), "{what}");
        let (at, zexts) = loads(ir, &sym);
        assert_eq!(at[0], ("_6.i".to_string(), 32), "{what}");
        assert!(
            at[1..]
                .iter()
                .all(|(x, w)| x.starts_with("_7.narrow.i.") && *w == 8),
            "{what}"
        );
        assert_eq!(zexts, ["_6.i"], "{what}");
        assert!(
            !part_of_access(&lines_of(ir, BLOCK), "_6.i", Target::Riscv32),
            "{what}"
        );
    }
    let nm = target32_ir::sext_index32();
    match lift(&nm.ir, &sym) {
        Err(e @ Error::Unsupported { .. }) => assert!(e.to_string().contains(nm.want), "{e}"),
        r => panic!("{}: {r:?}", nm.what),
    }
    let host = target32_ir::host_zext_i32(ir::ir_host());
    match lift(&host, &symbol(&host, BLOCK)) {
        Err(e @ Error::Unsupported { .. }) => {
            assert!(e.to_string().contains(HOST_ZEXT_I32), "{e}")
        }
        r => panic!("the host's `zext` to `i32`: {r:?}"),
    }
}

/// RV32IM's `count_lengths`, both copies (#545): the index of `counts`,
/// `zext nneg i8 (and i8 %_11, 15) to i32`, is part of the access, so
/// each of the 16 loads of the fold reads the `and` (an `i8`, bounded at
/// 15 by its mask, as on the host), and no `zext` is left. With a second
/// use of the `zext` (`target32_ir::count_lengths_second_use`) it stays
/// an instruction, bounded below `2^8` on its form alone, and the access
/// into the 16 words of `counts` is refused by that bound.
#[test]
fn the_rv32im_count_lengths_index_is_its_mask() {
    for ir in [deflate32(), huffman32()] {
        let (sym, m) = count_lengths32(ir);
        let (at, zexts) = loads(&m, &sym);
        assert_eq!(at.len(), 16, "{sym}");
        assert!(
            at.iter().all(|(x, w)| x.ends_with("_10") && *w == 8),
            "{at:?}"
        );
        assert!(zexts.iter().all(|z| !z.ends_with("_0.i4")), "{zexts:?}");
        let nm = target32_ir::count_lengths_second_use(ir);
        let (sym, m) = count_lengths32(&nm.ir);
        match lift(&m, &sym) {
            Err(e @ Error::Unsupported { .. }) => assert!(e.to_string().contains(nm.want), "{e}"),
            r => panic!("{}: {r:?}", nm.what),
        }
    }
}

//! Arrays and scalars passed by reference (#360, `recant_lift::memory`,
//! `recant_lift::wrap`): the fourth fixture (`recant-lift-kernels/src/arrays.rs`)
//! lifted, run with its data memory on the R-MIR interpreter, the backend
//! and the emulator, forward and backward, against native code; the
//! workload suite's ChaCha20 rounds against the suite's golden model; and
//! the refusals.

#[allow(dead_code)]
use crate::support;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::{FUEL, Wrapped};
use recant_lift::{Contract, Error, Lifted};
use recant_lift_kernels::chacha20;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use support::words;

// the suite's AES (#368); clippy counts this one `#[path]` module twice
#[path = "../../../recant-workloads/src/aes128.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod aes128;
// the suite's code-length count (#387)
#[path = "../../../recant-workloads/src/huffman.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod huffman;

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

pub(crate) fn wrapped(l: &Lifted) -> &Wrapped {
    l.memory.as_ref().expect("a program with the data memory")
}

/// The end of the wrapped program's forward run from the integer inputs
/// `args` and the data memory `mem`, and the end it must have: `mem`
/// with each stored word `stored[k]`, the returned words `rets` in their
/// outputs and, under the copy contract, each touched word in its input
/// variable. Both directions run on the interpreter, the backend and the
/// emulator; the backward run from the end gives the start back.
pub(crate) fn check(
    l: &Lifted,
    args: &[u32],
    mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) -> Vec<u32> {
    let w = wrapped(l);
    assert_eq!(mem.len() as u32, w.msize());
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let vars = w.module.vars.len();
    let mut end = start.clone();
    let mut k = 0;
    for (word, x) in w.memory.words.iter().zip(&w.inputs) {
        let a = w.memory.address(word) as usize;
        if l.contract == Contract::Copy {
            end[*x] = mem[a];
        }
        if word.stored {
            end[vars + a] = stored[k];
            k += 1;
        }
    }
    assert_eq!(k, stored.len());
    for (j, r) in rets.iter().enumerate() {
        end[l.outputs[j]] = *r;
    }
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "the park-flag check");
    assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 1_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
    end
}

/// The kernel: the workload suite's own ChaCha20 rounds
/// (`chacha20::rounds`, the 20 rounds on the state in place), lifted
/// from its `&mut [u32; 16]`: rustc keeps the state in registers across
/// the loop, so the lift has 16 loads, an in-place loop of 10 double
/// rounds and 16 stores. On the suite's golden vectors' inputs (RFC 8439
/// §2.3.2 and A.1: the rounds plus the initial state are the block the
/// suite checks against those vectors) and a seeded sweep, the lifted
/// rounds give the golden model's words on all three machines.
#[test]
fn chacha20_rounds_lift_and_match_the_golden_model() {
    let l = lifted("arrays::chacha20::rounds");
    let w = wrapped(&l);
    assert_eq!((w.msize(), w.memory.words.len()), (16, 16));
    assert!(w.memory.words.iter().all(|w| w.stored));
    println!("rounds: {:?} {:?}", l.contract, l.stats);
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let mut states = vec![chacha20::initial_state(&key, 1, &nonce)];
    for counter in 0..3 {
        states.push(chacha20::initial_state(&[0; 32], counter, &[0; 12]));
    }
    let sweep = words(16 * 6, 360);
    states.extend(
        sweep
            .chunks(16)
            .map(|c| <[u32; 16]>::try_from(c).expect("16")),
    );
    for (i, init) in states.iter().enumerate() {
        let mut want = *init;
        chacha20::rounds(&mut want);
        check(&l, &[], init, &[], &want);
        if i < 4 {
            let (k, n, c) = if i == 0 {
                (key, nonce, 1)
            } else {
                ([0; 32], [0; 12], i as u32 - 1)
            };
            let block: Vec<u32> = want
                .iter()
                .zip(init)
                .map(|(x, y)| x.wrapping_add(*y))
                .collect();
            assert_eq!(block, chacha20::block_words(&k, c, &n).to_vec());
        }
    }
}

/// A result through a `&mut` scalar (#263): `*x += y`.
#[test]
fn a_mut_scalar_is_written_back() {
    let l = lifted("arrays::accumulate");
    for (x, y) in words(40, 1).into_iter().zip(words(40, 2)) {
        check(&l, &[y], &[x], &[], &[x.wrapping_add(y)]);
    }
}

/// Two arrays (the written `a` at words 0..4, the read `b` at 4..8) and a
/// returned word; `a[2]` is never touched and stays in memory.
#[test]
fn two_arrays_and_a_returned_word() {
    let l = lifted("arrays::mix");
    let w = wrapped(&l);
    let bases: Vec<u32> = w.memory.arrays.iter().map(|a| a.base).collect();
    assert_eq!((bases, w.msize()), (vec![0, 4], 8));
    let ws = words(8 * 20, 3);
    for m in ws.chunks(8) {
        let (mut a, b) = ([m[0], m[1], m[2], m[3]], [m[4], m[5], m[6], m[7]]);
        let r = native_mix(&mut a, &b);
        check(&l, &[], m, &[r], &[a[0], a[3]]);
    }
}

/// `u8` elements, each zero-extended in its own data word.
#[test]
fn narrow_elements() {
    let l = lifted("arrays::bytes");
    for m in words(4 * 20, 4).chunks(4) {
        let mut s = [m[0] as u8, m[1] as u8, m[2] as u8, m[3] as u8];
        let mem: Vec<u32> = s.iter().map(|b| u32::from(*b)).collect();
        native_bytes(&mut s);
        check(
            &l,
            &[],
            &mem,
            &[],
            &[u32::from(s[0]), u32::from(s[1]), u32::from(s[3])],
        );
    }
}

/// Store-through (#685) trims redundant stored-output variables on `Copy`
/// kernels with `>= 2` constant-offset stores and no `#387` shadow, while
/// single-store and shadow kernels keep the classic wrapper.
#[test]
fn store_through_trims_outputs_and_keeps_classic_fallback() {
    for (name, stored) in [
        ("arrays::mix", 2usize),
        ("arrays::bytes", 3),
        ("arrays::chacha20::rounds", 16),
        ("arrays::aes128::sub_bytes_table", 16),
    ] {
        let l = lifted(name);
        let w = wrapped(&l);
        assert_eq!(l.contract, Contract::Copy, "{name}");
        assert_eq!(
            w.program.vars.len(),
            l.program.vars.len() - (stored - 1),
            "{name} trims stored_count - 1 vars"
        );
        let rets = l.outputs.len() - stored;
        let scratch = l.outputs[rets];
        assert_eq!(w.outputs, vec![scratch; stored], "{name} shared scratch");
        assert_eq!(w.var(&l, scratch), Some(scratch), "{name} keeps scratch");
        assert_eq!(
            w.var(&l, l.outputs[rets + 1]),
            None,
            "{name} drops extra stored output"
        );
    }
    // Single stored word (`accumulate`) and `#387` written shadow
    // (`count_lengths`) stay on the classic inline wrapper.
    for name in ["arrays::accumulate", "arrays::huffman::count_lengths"] {
        let l = lifted(name);
        let w = wrapped(&l);
        assert_eq!(w.program.vars.len(), l.program.vars.len(), "{name}");
    }
}

#[path = "../../../recant-lift-kernels/src/arrays.rs"]
// the fixture's own `extern crate alloc` is this crate root's here
#[allow(dead_code, unused_extern_crates)]
pub(crate) mod native;

fn native_mix(a: &mut [u32; 4], b: &[u32; 4]) -> u32 {
    native::mix(a, b)
}

fn native_bytes(s: &mut [u8; 4]) {
    native::bytes(s)
}

fn refusal(name: &str) -> String {
    match recant_lift::lift(ir(), name) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{name}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{name} lifted"),
    }
}

/// What the lifter cannot bound or order is refused by name.
#[test]
fn unbounded_or_unordered_accesses_are_refused() {
    // a store at a run-time index lifts (#387), with its shadow
    let l = lifted("arrays::store_index");
    assert_eq!(wrapped(&l).memory.arrays[0].shadow, Some(8));
    // x86_64 rustc unrolls the main loop to constant-index stores outside the
    // returning block; aarch64 rustc keeps the run-time-indexed loop store
    let c = refusal("arrays::refused_loop_store");
    let ok = c.contains("store outside the block that returns")
        || c.contains("a store at a run-time index in a loop");
    assert!(ok, "{c}");
}

/// A function `@f` on the arrays `a` (8 bytes, written) and `b` (8
/// bytes, read) and the word `y`, with the body `body` (hand-written, in
/// rustc's form: the twins of recant-smt's `tests/certs/mem_reader.rs`),
/// and the `noreturn` panic function as rustc declares it (#509).
fn hand(body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align 4 dereferenceable(8) %a, ptr noalias noundef readonly align 4 dereferenceable(8) %b, i32 noundef %y) {{\n{body}}}\n\ndeclare void @panic() unnamed_addr #0\n\nattributes #0 = {{ cold noinline noreturn nonlazybind uwtable \"probe-stack\"=\"inline-asm\" \"target-cpu\"=\"x86-64\" }}\n"
    )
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

/// Each memory rule's near miss is refused by name: a load after its
/// store, a word loaded twice, a store in a block that branches, a
/// panic block's store (never carried into the return), two returns
/// storing different words, a pointer that may alias (no `noalias`), an
/// offset past 2^32 bytes, an access past the array.
#[test]
fn near_misses_of_the_memory_rules_are_refused() {
    let gep = |v: &str, p: &str, k: u64| {
        format!("  %{v} = getelementptr inbounds nuw i8, ptr %{p}, i64 {k}\n")
    };
    hand_refused(
        &hand(
            "start:\n  store i32 %y, ptr %a, align 4\n  %x = load i32, ptr %a, align 4\n  ret void\n",
        ),
        "a load of a word after its store",
    );
    hand_refused(
        &hand(
            "start:\n  %x = load i32, ptr %b, align 4\n  %z = load i32, ptr %b, align 4\n  store i32 %x, ptr %a, align 4\n  ret void\n",
        ),
        "a word loaded twice",
    );
    hand_refused(
        &hand(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %t, label %done\nt:\n  store i32 %y, ptr %a, align 4\n  br label %done\ndone:\n  ret void\n",
        ),
        // the walk of fixed arrays takes a store at a constant offset in a
        // block that branches (#1031): `%a`'s word is the caller's on the
        // other arm
        "a byte of `%a` stored on one arm of a branch only",
    );
    hand_refused(
        &hand(&format!(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %bad, label %ok\nbad:\n{}  store i32 %y, ptr %p, align 4\n  tail call void @panic() #1\n  unreachable\nok:\n  store i32 %y, ptr %a, align 4\n  ret void\n",
            gep("p", "a", 4)
        )),
        "a store into an array in a block that ends with no return (a panic block)",
    );
    hand_refused(
        &hand(&format!(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %t, label %e\nt:\n  store i32 %y, ptr %a, align 4\n  ret void\ne:\n{}  store i32 %y, ptr %q, align 4\n  ret void\n",
            gep("q", "a", 4)
        )),
        "two returns that store different words",
    );
    hand_refused(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noundef align 4 dereferenceable(8) %a, ptr noundef align 4 dereferenceable(8) %b) {\nstart:\n  %x = load i32, ptr %b, align 4\n  store i32 %x, ptr %a, align 4\n  ret void\n}\n",
        "that is not `noalias` and `dereferenceable`",
    );
    hand_refused(
        &hand(&format!(
            "start:\n{}{}  %x = load i32, ptr %q, align 4\n  store i32 %x, ptr %a, align 4\n  ret void\n",
            gep("p", "a", 4_294_967_292),
            gep("q", "p", 8)
        )),
        "at an offset of 2^32 bytes or more",
    );
    hand_refused(
        &hand(&format!(
            "start:\n{}  %x = load i32, ptr %p, align 4\n  store i32 %x, ptr %a, align 4\n  ret void\n",
            gep("p", "b", 8)
        )),
        "misaligned or past the array",
    );
}

/// The kernel's program with the data memory on core.bend's `exec`
/// (Bend 2): the wrapped ChaCha20 rounds, lowered by recant-syntax to core
/// terms, run forward from each start (then backward from its outcome)
/// and backward from the golden model's end, give the same stores as the
/// R-MIR interpreter, the backend and the emulator (`check`): the golden
/// model's words in the data memory, and the start back. Run it with
/// `cargo test -p recant-lift --test arrays -- --ignored core_bend`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn chacha20_rounds_runs_on_core_bend() {
    let l = lifted("arrays::chacha20::rounds");
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let swept = words(16, 361);
    let inits = [
        chacha20::initial_state(&key, 1, &nonce),
        <[u32; 16]>::try_from(&swept[..16]).expect("16"),
    ];
    let ends: Vec<(Vec<u32>, Vec<u32>)> = inits
        .iter()
        .map(|init| {
            let mut rounds = *init;
            chacha20::rounds(&mut rounds);
            (init.to_vec(), check(&l, &[], init, &[], &rounds))
        })
        .collect();
    on_core_bend(&l, &ends, "recant-lift-arrays");
}

/// Each `(mem, end)` of `ends` (a start data memory and the end that
/// [`check`] gave from it, no integer inputs) on core.bend's `exec`: the
/// forward run and back gives the end then the start, the backward run
/// from the end gives the start. `tag` names the run's files: each test
/// needs its own, as tests run in parallel.
#[cfg(feature = "opt-in")]
fn on_core_bend(l: &Lifted, ends: &[(Vec<u32>, Vec<u32>)], tag: &str) {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;
    let w = wrapped(l);
    let t = recant_ast::lower::lower(&w.program).expect("core terms");
    let mut execs = Vec::new();
    let mut want = Vec::new();
    for (mem, end) in ends {
        let mut start = w.store(l, &[]);
        start.extend_from_slice(mem);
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
        execs.push(exec(true, false, end));
        want.push(vec![Outcome::Ok(end.clone()), Outcome::Ok(start.clone())]);
        want.push(vec![Outcome::Ok(start)]);
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let got = exec_all(core, &execs, tag).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// The suite's AES S-box table as data words, after the state's.
fn sbox_image(state: &[u8; 16]) -> Vec<u32> {
    let mut mem: Vec<u32> = state.iter().map(|b| u32::from(*b)).collect();
    mem.extend(aes128::SBOX.iter().map(|b| u32::from(*b)));
    mem
}

/// SubBytes of `state` by the suite's computed S-box (`aes128::sbox`),
/// as data words.
fn sub_bytes(state: &[u8; 16]) -> Vec<u32> {
    state.iter().map(|b| u32::from(aes128::sbox(*b))).collect()
}

/// The byte-table kernel (#368): the suite's AES SubBytes by lookups in
/// the constant global `aes128::SBOX`, lifted from its `&mut [u8; 16]`:
/// 16 byte loads, 16 `i8` loads at a run-time index (`zext i8`, so below
/// the table's 256 words) and 16 stores in the returning block. The state
/// sits at words 0..16, the table at 16..272. On the FIPS-197 Appendix B
/// round-1 state and a sweep, the lifted program equals the suite's
/// computed S-box on the three machines, forward and backward.
#[test]
fn aes_sub_bytes_table_lifts_and_matches_the_golden_model() {
    let l = lifted("arrays::aes128::sub_bytes_table");
    let w = wrapped(&l);
    let sbox: Vec<u32> = aes128::SBOX.iter().map(|b| u32::from(*b)).collect();
    assert_eq!(w.memory.tables(), vec![(16, &sbox[..])]);
    assert_eq!((w.msize(), w.memory.words.len()), (16 + 256, 16));
    assert!(w.memory.words.iter().all(|w| w.stored));

    // #683 forwards each single-return SBOX load directly into its output copy
    // (16 MXORs total instead of 16 compute + 16 uncompute).
    assert_eq!(
        crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Xor),
        16
    );
    assert_eq!(l.stats.ancillas, 0);
    println!("sub_bytes_table: {:?} {:?}", l.contract, l.stats);
    for (i, state) in aes_states().iter().enumerate() {
        let mut want = *state;
        aes128::sub_bytes_table(&mut want);
        assert_eq!(want.map(u32::from).to_vec(), sub_bytes(state));
        check(&l, &[], &sbox_image(state), &[], &sub_bytes(state));
        if i == 0 {
            assert_eq!(want[..4], [0xd4, 0x27, 0x11, 0xae]);
        }
    }
}

/// The FIPS-197 Appendix B round-1 state, then a sweep that covers
/// every byte value.
fn aes_states() -> Vec<[u8; 16]> {
    let mut states = vec![[
        0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2, 0x2b, 0x9a, 0xc6, 0x8d, 0x2a, 0xe9, 0xf8, 0x48,
        0x08,
    ]];
    states.extend((0..16).map(|k| core::array::from_fn(|i| (16 * k + i) as u8)));
    let sweep = words(4 * 4, 368);
    states.extend(sweep.chunks(4).map(|c| {
        let b: Vec<u8> = c.iter().flat_map(|x| x.to_le_bytes()).collect();
        <[u8; 16]>::try_from(b).expect("16")
    }));
    states
}

/// The byte-table kernel on core.bend: the FIPS-197 state and one swept
/// state, as on the other machines. Run it with `cargo test -p
/// recant-lift --test arrays -- --ignored core_bend`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn aes_sub_bytes_table_runs_on_core_bend() {
    let l = lifted("arrays::aes128::sub_bytes_table");
    let states = aes_states();
    let ends: Vec<(Vec<u32>, Vec<u32>)> = [states[0], states[17]]
        .iter()
        .map(|s| {
            let mem = sbox_image(s);
            let end = check(&l, &[], &mem, &[], &sub_bytes(s));
            (mem, end)
        })
        .collect();
    on_core_bend(&l, &ends, "recant-lift-aes-table");
}

/// The data memory of the store kernel (#387): `lengths` at words 0..16,
/// `counts` at 16..32, and `shadow` in the shadow of `counts` (32..48).
fn count_image(lengths: &[u8; 16], counts: &[u16; 16], shadow: u32) -> Vec<u32> {
    let mut mem: Vec<u32> = lengths.iter().map(|b| u32::from(*b)).collect();
    mem.extend(counts.iter().map(|c| u32::from(*c)));
    mem.extend((0..16).map(|i| shadow.rotate_left(i)));
    mem
}

/// The inputs of the store kernel: Appendix B's fixed literal/length
/// code lengths (RFC 1951 §3.2.6, symbols 0..16: all 8), one length per
/// symbol of 0..16, all 15, and a sweep, each with a count it adds to.
fn count_inputs() -> Vec<([u8; 16], [u16; 16])> {
    let mut v = vec![
        ([8; 16], [0; 16]),
        (core::array::from_fn(|i| i as u8), [0; 16]),
        ([15; 16], core::array::from_fn(|i| 0xfff0 + i as u16)),
    ];
    let sweep = words(8 * 4, 387);
    v.extend(sweep.chunks(8).map(|c| {
        let b: Vec<u8> = c[..4].iter().flat_map(|x| x.to_le_bytes()).collect();
        let n: Vec<u16> = c[4..]
            .iter()
            .flat_map(|x| [*x as u16, (x >> 16) as u16])
            .collect();
        let n: Vec<u16> = n.iter().cycle().take(16).copied().collect();
        (
            <[u8; 16]>::try_from(b).expect("16"),
            <[u16; 16]>::try_from(n).expect("16"),
        )
    }));
    v
}

/// The store kernel (#387): the suite's DEFLATE code-length count
/// (`huffman::count_lengths`, step 1 of the canonical codes), lifted from
/// its `&[u8; 16]` and `&mut [u16; 16]`: 16 byte loads and 16
/// read-modify-writes of `counts` at a run-time index (`and i8 %l, 15`),
/// each an `i16` load and an `i16` store. `counts` is written, so it has a
/// shadow at words 32..48 (msize 48), and each store is a 5-statement narrow
/// read-modify-write on a carrier word with no history word (#482). On RFC 1951's fixed code lengths and a sweep, the
/// lifted program equals the suite's function on the three machines,
/// forward and backward, and gives the shadow back as it found it.
#[test]
fn count_lengths_lifts_and_matches_the_golden_model() {
    let l = lifted("arrays::huffman::count_lengths");
    let w = wrapped(&l);
    assert_eq!(w.memory.arrays[1].shadow, Some(32));
    assert_eq!((w.msize(), w.memory.words.len()), (48, 32));
    assert_eq!(w.memory.words.iter().filter(|w| w.stored).count(), 16);
    assert_eq!(l.contract, Contract::Copy);

    assert_eq!(
        l.roles
            .iter()
            .filter(|r| **r == recant_lift::walk::Role::History)
            .count(),
        0
    );
    assert_eq!(
        l.roles
            .iter()
            .filter(|r| **r == recant_lift::walk::Role::Carrier)
            .count(),
        16
    );
    // each direction: 16 shadow moves and two exchanges per read-modify-write;
    // 16 copies out (once), and no load of `counts`
    assert_eq!(
        crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Exch),
        2 * (16 + 2 * 16)
    );
    assert_eq!(
        crate::support::memory_ops(&l.program, recant_ast::ast::MemOp::Xor),
        16
    );
    println!("count_lengths: {:?} {:?}", l.contract, l.stats);
    for (i, (lengths, counts)) in count_inputs().iter().enumerate() {
        let mut want = *counts;
        huffman::count_lengths(lengths, &mut want);
        let stored: Vec<u32> = want.iter().map(|c| u32::from(*c)).collect();
        check(
            &l,
            &[],
            &count_image(lengths, counts, 0x9e37_79b9),
            &[],
            &stored,
        );
        if i == 1 {
            assert_eq!(want, [1; 16]);
        }
    }
}

/// The store kernel on core.bend: the fixed code lengths and one swept
/// input, as on the other machines.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn count_lengths_runs_on_core_bend() {
    let l = lifted("arrays::huffman::count_lengths");
    let ends: Vec<(Vec<u32>, Vec<u32>)> = [0, 3]
        .iter()
        .map(|&i| {
            let (lengths, counts) = count_inputs()[i];
            let mut want = counts;
            huffman::count_lengths(&lengths, &mut want);
            let mem = count_image(&lengths, &counts, 0x9e37_79b9);
            let stored: Vec<u32> = want.iter().map(|c| u32::from(*c)).collect();
            (mem.clone(), check(&l, &[], &mem, &[], &stored))
        })
        .collect();
    on_core_bend(&l, &ends, "recant-lift-count-lengths");
}

//! A constant `i32` call argument (#970) on its real program: the RV32IM
//! IR of the whole `recant-workloads` library's `poly1305::key_gen`
//! passes counter `0` to `chacha20::block_words`. The lifter inlines it,
//! and the lifted program runs forward and backward on R-MIR and PISA-T
//! bit-exact against the native function on RFC 8439 §2.6.2's and
//! Appendix A.4's keys and on boundary keys and nonces; the one-line near
//! misses are refused by name; the IR mutant with counter `1` lifts to a
//! program the RFC vectors catch. A call of `-1` and `42` for parameters
//! `%x` and `%x1` lifts and runs like the native function.

use crate::const_args_edge;
use crate::key_gen_ir::{self, COUNTER};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::{chacha20, poly1305};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// Lifted `l` run from `start` forward and backward on R-MIR and PISA-T
/// (each backward run giving back the start), through its data memory
/// when it has one: the end state, the forward R-MIR activation steps
/// and PISA-T instructions, as recant-meter counts them.
fn both_engines(l: &Lifted, start: &[u32]) -> (Vec<u32>, (u64, u64)) {
    let (module, msize) = match &l.memory {
        Some(w) => (&w.module, Some(w.msize())),
        None => (&l.module, None),
    };
    let c = recant_mir::wf::check(module).expect("checked");
    let (end, rmir) = recant_meter::measure(|| run(&c, Dir::Forward, FUEL, 64, start));
    let end = end.expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.to_vec()));
    let p = match msize {
        Some(m) => recant_backend::compile_mem(&c, m),
        None => recant_backend::compile(&c),
    };
    let p = p.expect("compiles");
    let mut pisa = 0;
    for (from, to, dir) in [
        (start, &end[..], EmuDir::Forward),
        (&end[..], start, EmuDir::Backward),
    ] {
        let (o, work) = recant_meter::measure(|| p.run(p.load(from, dir), 20_000_000));
        match o {
            Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
            o => panic!("PISA-T {dir:?}: {o:?}"),
        }
        if dir == EmuDir::Forward {
            pisa = work.get(recant_meter::Unit::Emu);
        }
    }
    (end, (rmir.get(recant_meter::Unit::Interp), pisa))
}

/// The lifted `key_gen` on `key` and `nonce`: the 32 key bytes (its eight
/// result words), after checking the inputs stay; and the steps.
fn key_gen(l: &Lifted, key: &[u8; 32], nonce: &[u8; 12]) -> ([u8; 32], (u64, u64)) {
    let w = l
        .memory
        .as_ref()
        .expect("`key_gen` reads `%key` and `%nonce`");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32)> = arrays.iter().map(|a| (a.param.as_str(), a.bytes)).collect();
    assert_eq!(named, [("key", 32), ("nonce", 12)]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (a, bytes) in [(0, &key[..]), (1, &nonce[..])] {
        for (k, word) in bytes.chunks(4).enumerate() {
            mem[arrays[a].base as usize + k] = u32::from_le_bytes(word.try_into().expect("4"));
        }
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let (end, steps) = both_engines(l, &start);
    assert_eq!(end[vars..], start[vars..], "the inputs stay");
    assert_eq!(l.outputs.len(), 8, "eight result words");
    let mut out = [0u8; 32];
    for (k, &o) in l.outputs.iter().enumerate() {
        let v = w.var(l, o).expect("a result word");
        out[4 * k..4 * k + 4].copy_from_slice(&end[v].to_le_bytes());
    }
    (out, steps)
}

fn bytes<const N: usize>(hex: &str) -> [u8; N] {
    let v: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    v.try_into().expect("length")
}

/// RFC 8439 §2.6.2 and Appendix A.4 #1 to #3: key, nonce, one-time key.
const RFC: [(&str, &str, &str); 4] = [
    (
        "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f",
        "000000000001020304050607",
        "8ad5a08b905f81cc815040274ab29471a833b637e3fd0da508dbb8e2fdd1a646",
    ),
    (
        "0000000000000000000000000000000000000000000000000000000000000000",
        "000000000000000000000000",
        "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7",
    ),
    (
        "0000000000000000000000000000000000000000000000000000000000000001",
        "000000000000000000000002",
        "ecfa254f845f647473d3cb140da9e87606cb33066c447b87bc2666dde3fbb739",
    ),
    (
        "1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0",
        "000000000000000000000002",
        "965e3bc6f9ec7ed9560808f4d229f94b137ff275ca9b3fcbdd59deaad23310ae",
    ),
];

/// The RFC's keys and nonces, then all zeros, all ones, alternating bits
/// and each word's lowest and highest bit alone.
fn inputs() -> Vec<([u8; 32], [u8; 12])> {
    let mut out: Vec<([u8; 32], [u8; 12])> =
        RFC.iter().map(|(k, n, _)| (bytes(k), bytes(n))).collect();
    let ends: Vec<u8> = (0..44).map(|b| [0x01, 0, 0, 0x80][b % 4]).collect();
    let (key, nonce) = ends.split_at(32);
    out.extend([
        ([0; 32], [0; 12]),
        ([0xff; 32], [0xff; 12]),
        ([0x55; 32], [0xaa; 12]),
        ([0xaa; 32], [0x55; 12]),
        (key.try_into().expect("32"), nonce.try_into().expect("12")),
    ]);
    out
}

#[test]
fn key_gen_lifts_and_matches_native_on_rfc_8439() {
    let ir = ir();
    let sym = key_gen_ir::key_gen(ir);
    let body = key_gen_ir::body(ir, &sym);
    let call: Vec<&str> = body.lines().filter(|l| l.contains(COUNTER)).collect();
    assert_eq!(call.len(), 1, "one call passes counter 0");
    assert!(call[0].contains(&format!("call void @{}(", key_gen_ir::block_words(ir))));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("poly1305::key_gen: {e}"));
    let text = recant_lift::inlined(ir, &sym).expect("inlines");
    assert!(!text.iter().any(|t| t.contains("call void @_R")), "no call");
    for (k, (key, nonce, otk)) in RFC.iter().enumerate() {
        let got = key_gen(&l, &bytes(key), &bytes(nonce)).0;
        assert_eq!(got, bytes::<32>(otk), "RFC 8439 vector {k}");
    }
    let mut steps = (0, 0);
    for (key, nonce) in inputs() {
        let (got, s) = key_gen(&l, &key, &nonce);
        assert_eq!(
            got,
            poly1305::key_gen(&key, &nonce),
            "{key:02x?} {nonce:02x?}"
        );
        steps = s;
    }
    println!(
        "poly1305::key_gen: R-MIR {} steps, PISA-T {} steps",
        steps.0, steps.1
    );
}

#[test]
fn key_gen_near_misses_are_refused_by_name_by_the_lifter() {
    let ir = ir();
    let sym = key_gen_ir::key_gen(ir);
    for nm in key_gen_ir::near_misses(ir) {
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        let (_, e) = recant_lift::inlined(&nm.ir, &sym).expect_err(nm.what);
        assert!(e.contains(nm.names), "{} (inliner): {e}", nm.what);
    }
}

#[test]
fn a_counter_mutant_lifts_to_a_program_the_rfc_vectors_catch() {
    let ir = ir();
    let sym = key_gen_ir::key_gen(ir);
    let mutant = key_gen_ir::edit(ir, &sym, COUNTER, |l| {
        l.replacen(COUNTER, "i32 noundef 1,", 1)
    });
    let l = recant_lift::lift(&mutant, &sym).expect("the mutant lifts");
    for (key, nonce, otk) in RFC {
        let (key, nonce) = (bytes(key), bytes(nonce));
        let got = key_gen(&l, &key, &nonce).0;
        assert_ne!(got, bytes::<32>(otk), "the mutant is caught");
        assert_eq!(got[..], chacha20::block(&key, 1, &nonce)[..32], "block 1");
    }
}

#[test]
fn a_call_of_minus_one_and_42_for_x_and_x1_lifts_and_runs_like_native() {
    let ir = key_gen_ir::edge_ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let sym = key_gen_ir::symbol(ir, "const_args", "edge", "caller");
    let text = recant_lift::inlined(ir, &sym).expect("inlines").join("\n");
    for line in [
        "%inl.0._0.i1 = add i32 42, -1",
        "tail call noundef i32 @llvm.fshl.i32(i32 42, i32 42, i32 3)",
        "%inl.0._4 = xor i32 %inl.0._0.i4, -1",
    ] {
        assert!(text.contains(line), "{line}");
    }
    assert!(!text.contains("%x"), "no parameter name is left");
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("edge::caller: {e}"));
    assert!(l.memory.is_none(), "no data memory");
    let (end, _) = both_engines(&l, &l.store(&[]));
    let got: Vec<u32> = l.outputs.iter().map(|&o| end[o]).collect();
    assert_eq!(got, const_args_edge::caller());
}

//! `poly1305::mac` (#1017, slice S4 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library, at its message's
//! capacity 16: `limbs` and `mul_mod` inlined (`mul_mod`'s `%t` moved to
//! the entry block), its `i128` lines as four words beside two-word `i64`
//! values and the message slice, its accumulator `%h` and limbs `%r` read
//! across blocks, its block buffer `%b` as 17 byte cells, and its block
//! and byte loops unrolled at the capacity. The lifted program runs
//! forward and backward on R-MIR and PISA-T bit-exact against the native
//! function on RFC 8439 Appendix A.3's 16-byte vectors #5, #6 and #9
//! (the final reduction's `h >= p` edges), on messages of 0, 1, 7, 15
//! and 16 bytes under RFC 8439 §2.5.2's key, and on other keys; the
//! one-line near misses are refused by name, and each IR mutant lifts to
//! a program the inputs catch. recant-smt's twin proves its parts for
//! all inputs.

use crate::mac_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::poly1305;

fn ir() -> &'static str {
    mac_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lifted(ir: &str) -> Lifted {
    recant_lift::lift_with(ir, &mac_ir::symbol(ir), &mac_ir::SLICES)
        .unwrap_or_else(|e| panic!("mac: {e}"))
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect()
}

fn key(hex: &str) -> [u8; 32] {
    bytes(hex).try_into().expect("32 bytes")
}

/// RFC 8439 Appendix A.3 #5, #6 and #9: key, 16-byte message, tag.
const A3: [(&str, &str, &str); 3] = [
    (
        "0200000000000000000000000000000000000000000000000000000000000000",
        "ffffffffffffffffffffffffffffffff",
        "03000000000000000000000000000000",
    ),
    (
        "02000000000000000000000000000000ffffffffffffffffffffffffffffffff",
        "02000000000000000000000000000000",
        "03000000000000000000000000000000",
    ),
    (
        "0200000000000000000000000000000000000000000000000000000000000000",
        "fdffffffffffffffffffffffffffffff",
        "faffffffffffffffffffffffffffffff",
    ),
];

/// RFC 8439 §2.5.2's key and message.
const KEY: &str = "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b";
const MSG: &[u8] = b"Cryptographic Forum Research Group";

/// The inputs: A.3's vectors; RFC 8439 §2.5.2's key on its message's
/// first 0, 1, 7, 15 and 16 bytes; all-ones keys and messages, and a key
/// of `r = 1`, on lengths 0 to 16.
pub(crate) fn cases() -> Vec<([u8; 32], Vec<u8>)> {
    let mut out: Vec<([u8; 32], Vec<u8>)> = A3.iter().map(|(k, m, _)| (key(k), bytes(m))).collect();
    for n in [0, 1, 7, 15, 16] {
        out.push((key(KEY), MSG[..n].to_vec()));
    }
    let ones = [0xff; 32];
    let mut one = [0u8; 32];
    one[0] = 1;
    for n in [0, 2, 3, 4, 5, 8, 9, 12, 13, 14, 16] {
        out.push((ones, vec![0xff; n]));
        out.push((
            one,
            (0..n as u8).map(|b| b.wrapping_mul(37) ^ 0x5a).collect(),
        ));
    }
    out
}

/// Lifted `l` on `(key, msg)`: the tag, from R-MIR forward (the backward
/// run giving back the start) and, when `pisa`, the same run on PISA-T
/// both ways.
pub(crate) fn tag(l: &Lifted, (key, msg): (&[u8; 32], &[u8]), pisa: bool) -> [u8; 16] {
    let w = l.memory.as_ref().expect("`mac` reads `%key` and `%msg.0`");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, bool)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.slice))
        .collect();
    assert_eq!(named, [("key", 32, false), ("msg.0", 16, true)]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (k, word) in key.chunks(4).enumerate() {
        mem[arrays[0].base as usize + k] = u32::from_le_bytes(word.try_into().expect("4"));
    }
    for (k, b) in msg.iter().enumerate() {
        mem[arrays[1].base as usize + k] = u32::from(*b);
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[msg.len() as u32]);
    start.extend_from_slice(&mem);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    assert_eq!(end[vars..], start[vars..], "the inputs stay");
    if pisa {
        let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 20_000_000) {
                Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
                o => panic!("PISA-T {dir:?}: {o:?}"),
            }
        }
    }
    assert_eq!(l.outputs.len(), 4, "four result words");
    let mut out = [0u8; 16];
    for (k, &o) in l.outputs.iter().enumerate() {
        let v = w.var(l, o).expect("a result word");
        out[4 * k..4 * k + 4].copy_from_slice(&end[v].to_le_bytes());
    }
    out
}

#[test]
fn mac_lifts_and_matches_native_forward_and_backward() {
    let l = lifted(ir());
    assert_eq!(l.inputs, [32; 9], "the length, then the key's eight words");
    for (k, m, t) in A3 {
        let (k, m) = (key(k), bytes(m));
        assert_eq!(poly1305::mac(&k, &m).to_vec(), bytes(t), "RFC 8439 A.3");
        assert_eq!(tag(&l, (&k, &m), true).to_vec(), bytes(t), "A.3 lifted");
    }
    let cases = cases();
    assert_eq!(cases.len(), 3 + 5 + 22);
    for (n, (k, m)) in cases.iter().enumerate() {
        let want = poly1305::mac(k, m);
        assert_eq!(tag(&l, (k, m), true), want, "case {n}: {} bytes", m.len());
    }
}

#[test]
fn mac_near_misses_are_refused_by_name_by_the_lifter() {
    let ir = ir();
    let sym = mac_ir::symbol(ir);
    for nm in mac_ir::near_misses(ir) {
        let e = recant_lift::lift_with(&nm.ir, &sym, &mac_ir::SLICES)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
    }
}

#[test]
fn mac_mutants_lift_to_programs_the_inputs_catch() {
    for (what, m) in mac_ir::mutants(ir()) {
        let l = lifted(&m);
        let caught = cases()
            .iter()
            .any(|(k, msg)| tag(&l, (k, msg), false) != poly1305::mac(k, msg));
        assert!(caught, "{what}: no input tells it apart");
    }
}

#[test]
fn mac_byte_loop_with_no_counter_is_refused_by_name() {
    let ir = mac_ir::unbounded(ir());
    let e = recant_lift::lift_with(&ir, &mac_ir::symbol(&ir), &mac_ir::SLICES)
        .expect_err("no bound")
        .to_string();
    let want = "(`%bb18~0` jumps back to `%bb16~0`) with no trip-count bound the lifter can state";
    assert!(e.contains(want), "{e}");
}

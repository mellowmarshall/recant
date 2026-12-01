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
//!
//! At Baseline A's capacity 34 (#962 S5: three iterations of the block
//! loop, the last a 2-byte block, and each one's byte loop unrolled: 6,796
//! instructions, under `embed::MAX_UNROLLED`) the lifted program gives RFC 8439
//! §2.5.2's tag on its 34-byte message, and the native tag on that key's
//! message cut at 0, 15, 16, 17, 32, 33 and 34 bytes, on A.3's 16-byte
//! vectors (A.3's other vectors are 48 bytes and longer) and on all-ones
//! and `r = 1` keys up to 34 bytes, forward and backward on both levels.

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

fn lifted_rfc(ir: &str) -> Lifted {
    recant_lift::lift_with(ir, &mac_ir::symbol(ir), &mac_ir::RFC_SLICES)
        .unwrap_or_else(|e| panic!("mac at capacity 34: {e}"))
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

/// Checked and optionally compiled lifted `poly1305::mac`, built once per
/// lifted module instead of on every test vector.
struct MacRunner<'a> {
    l: &'a Lifted,
    c: recant_mir::wf::Checked<'a>,
    p: Option<recant_backend::Compiled>,
}

impl<'a> MacRunner<'a> {
    fn new(l: &'a Lifted, cap: u32, pisa: bool) -> Self {
        let w = l.memory.as_ref().expect("`mac` reads `%key` and `%msg.0`");
        let named: Vec<(&str, u32, bool)> = w
            .memory
            .arrays
            .iter()
            .map(|a| (a.param.as_str(), a.bytes, a.slice))
            .collect();
        assert_eq!(named, [("key", 32, false), ("msg.0", cap, true)]);
        assert_eq!(l.outputs.len(), 4, "four result words");
        let c = recant_mir::wf::check(&w.module).expect("checked");
        let p = pisa.then(|| recant_backend::compile_mem(&c, w.msize()).expect("compiles"));
        Self { l, c, p }
    }

    fn tag(&self, (key, msg): (&[u8; 32], &[u8])) -> [u8; 16] {
        let w = self
            .l
            .memory
            .as_ref()
            .expect("`mac` reads `%key` and `%msg.0`");
        let arrays = &w.memory.arrays;
        let mut mem = vec![0u32; w.msize() as usize];
        for (k, word) in key.chunks(4).enumerate() {
            mem[arrays[0].base as usize + k] = u32::from_le_bytes(word.try_into().expect("4"));
        }
        for (k, b) in msg.iter().enumerate() {
            mem[arrays[1].base as usize + k] = u32::from(*b);
        }
        let vars = w.module.vars.len();
        let mut start = w.store(self.l, &[msg.len() as u32]);
        start.extend_from_slice(&mem);
        let end = run(&self.c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
        assert_eq!(
            run(&self.c, Dir::Backward, FUEL, 64, &end),
            Ok(start.clone())
        );
        assert_eq!(end[vars..], start[vars..], "the inputs stay");
        if let Some(p) = &self.p {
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
        let mut out = [0u8; 16];
        for (k, &o) in self.l.outputs.iter().enumerate() {
            let v = w.var(self.l, o).expect("a result word");
            out[4 * k..4 * k + 4].copy_from_slice(&end[v].to_le_bytes());
        }
        out
    }
}

#[test]
fn mac_lifts_and_matches_native_forward_and_backward() {
    let l = lifted(ir());
    assert_eq!(l.inputs, [32; 9], "the length, then the key's eight words");
    let r = MacRunner::new(&l, mac_ir::CAP, true);
    recant_meter::par::each(&A3, |&(k, m, t)| {
        let (k, m) = (key(k), bytes(m));
        assert_eq!(poly1305::mac(&k, &m).to_vec(), bytes(t), "RFC 8439 A.3");
        assert_eq!(r.tag((&k, &m)).to_vec(), bytes(t), "A.3 lifted");
    });
    let cases = cases();
    assert_eq!(cases.len(), 3 + 5 + 22);
    let idx: Vec<usize> = (0..cases.len()).collect();
    recant_meter::par::each(&idx, |&n| {
        let (k, m) = &cases[n];
        let want = poly1305::mac(k, m);
        assert_eq!(r.tag((k, m)), want, "case {n}: {} bytes", m.len());
    });
}

/// The inputs at capacity 34: RFC 8439 §2.5.2's key on its message cut
/// at the block edges, A.3's 16-byte vectors, and the all-ones and
/// `r = 1` keys on lengths past one block.
fn rfc_cases() -> Vec<([u8; 32], Vec<u8>)> {
    let mut out: Vec<([u8; 32], Vec<u8>)> = A3.iter().map(|(k, m, _)| (key(k), bytes(m))).collect();
    for n in [0, 15, 16, 17, 32, 33, 34] {
        out.push((key(KEY), MSG[..n].to_vec()));
    }
    let ones = [0xff; 32];
    let mut one = [0u8; 32];
    one[0] = 1;
    for n in [1, 17, 18, 31, 33, 34] {
        out.push((ones, vec![0xff; n]));
        out.push((
            one,
            (0..n as u8).map(|b| b.wrapping_mul(37) ^ 0x5a).collect(),
        ));
    }
    out
}

#[test]
fn mac_at_capacity_34_gives_rfc_8439_tag_forward_and_backward() {
    let l = lifted_rfc(ir());
    assert_eq!(l.inputs, [32; 9], "the length, then the key's eight words");
    let r = MacRunner::new(&l, mac_ir::RFC_CAP, true);
    let tag34 = bytes("a8061dc1305136c6c22b8baf0c0127a9");
    assert_eq!(MSG.len(), mac_ir::RFC_CAP as usize);
    assert_eq!(poly1305::mac(&key(KEY), MSG).to_vec(), tag34, "RFC 8439");
    let rfc = r.tag((&key(KEY), MSG));
    assert_eq!(rfc.to_vec(), tag34, "RFC 8439 §2.5.2 lifted");
    let cases = rfc_cases();
    assert_eq!(cases.len(), 3 + 7 + 12);
    let idx: Vec<usize> = (0..cases.len()).collect();
    recant_meter::par::each(&idx, |&n| {
        let (k, m) = &cases[n];
        let want = poly1305::mac(k, m);
        let got = r.tag((k, m));
        assert_eq!(got, want, "case {n}: {} bytes", m.len());
    });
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
    let mutants = mac_ir::mutants(ir());
    let cases = cases();
    recant_meter::par::each(&mutants, |(what, m)| {
        let l = lifted(m);
        let r = MacRunner::new(&l, mac_ir::CAP, false);
        let caught = cases
            .iter()
            .any(|(k, msg)| r.tag((k, msg)) != poly1305::mac(k, msg));
        assert!(caught, "{what}: no input tells it apart");
    });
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

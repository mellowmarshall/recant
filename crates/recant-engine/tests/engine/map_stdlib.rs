//! The automatic mapper (slice 11, issue #917) on zero-started scoped
//! ancillas at `msize == 0` and on the native Stdlib v0 `.rc` kernels:
//! `local x = 0 ... delocal x = 0` clean cells (the `x ^= 0` that
//! `delocal x = 0` lowers to no longer hides the mirrored uncompute), the
//! in-place reversible CRC-32 bit step of `scoped/crc32_byte.rc` (a literal
//! `^=` outside the bits the `if` condition masks), `scoped/siphash_round.rc`,
//! `chacha_quarter_round_inverse.rc`, and the named `Park` refusal of
//! `scoped/pid_struct.rc`. Every mapped kernel runs bit-exact forward
//! against its real reference and `recant_mir::interp`, ends every register
//! and latch clean, and runs backward to its exact initial state
//! (`map_mem::verify_mem`), on one PE and on a cluster of two.

use crate::map::{QR, example};
use crate::map_loop::parse_rc;
use crate::map_mem::{check_one_and_two_mem, verify_mem};
use recant_engine::map::{MapError, Mapped, Unsupported, map, map_mem, map_mem_on};
use recant_mir::wf;
use recant_workloads::qgemm::Lcg;
use recant_workloads::{chacha20, crc32};

/// Pin `(per-site regs, slots, cycles)` of the one-PE and two-PE mappings.
fn pin(
    name: &str,
    m1: &Mapped,
    m2: &Mapped,
    k1: (&[(usize, usize, usize)], usize, u64),
    k2: (&[(usize, usize, usize)], usize, u64),
) {
    let shape = |m: &Mapped| (m.regs.clone(), m.iteration.len(), m.plan.config.cycles());
    assert_eq!(
        shape(m1),
        (k1.0.to_vec(), k1.1, k1.2),
        "{name}: K=1 regs/slots/cycles"
    );
    assert_eq!(
        shape(m2),
        (k2.0.to_vec(), k2.1, k2.2),
        "{name}: K=2 regs/slots/cycles"
    );
}

/// A Q15 twiddle butterfly over one zero-started scoped ancilla `t`:
/// `t = round(b * w / 2^15)`, `ya = a + t`, `yb = a - t`, then `t` is
/// uncomputed and `delocal t = 0` checks it (unsigned-word Q15 domain,
/// `0 <= a, b, w <= 32767`; `yb` wraps).
const BUTTERFLY: &str = "\
a b w ya yb
procedure main
  local t = 0 do
    t += (b * w + 16384) >> 15;
    ya += a + t;
    yb += a - t;
    t -= (b * w + 16384) >> 15
  delocal t = 0";

fn butterfly_golden(s: &[u32]) -> Option<Vec<u32>> {
    let (a, b, w) = (s[0], s[1], s[2]);
    let t = (b * w + 16384) >> 15;
    Some(vec![a, b, w, a.wrapping_add(t), a.wrapping_sub(t), 0])
}

#[test]
fn zero_started_local_q15_butterfly_maps_at_msize_zero() {
    let m = parse_rc(BUTTERFLY);
    let c = wf::check(&m).expect("wf");
    let mut g = Lcg(917);
    let mut q15 = || g.next_u32() & 0x7FFF;
    let lanes = vec![
        vec![
            vec![0, 0, 0],
            vec![32767, 32767, 32767],
            vec![q15(), q15(), q15()],
        ],
        vec![
            vec![1000, 20000, 23170],
            vec![0, 32767, 16384],
            vec![q15(), q15(), q15()],
        ],
    ];
    let ((m1, _), (m2, _)) = check_one_and_two_mem(
        "q15_butterfly",
        &c,
        0,
        &[0, 1, 2],
        &lanes,
        &butterfly_golden,
    );
    assert_eq!(
        m1.sent,
        vec![0, 1, 2, 3, 4],
        "the clean ancilla t stays in the PE"
    );
    let m0 = map(&c, &[0, 1, 2], &lanes).expect("map");
    assert_eq!(m0.plan.config, m1.plan.config, "map == map_mem(_, 0)");
    pin(
        "q15_butterfly",
        &m1,
        &m2,
        (&[(6, 1, 2)], 44, 132),
        (&[(3, 0, 0), (3, 1, 4)], 66, 198),
    );
}

#[test]
fn unclean_or_mismatched_delocal_is_still_refused() {
    let lanes = [vec![vec![1, 2, 3]]];
    let refused = |name: &str, src: &str| {
        assert_ne!(src, BUTTERFLY, "{name}: the mutation applies");
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        let one = map(&c, &[0, 1, 2], &lanes).map(|m| m.sent);
        let two = map_mem_on(&c, 0, &[0, 1, 2], &lanes, 2).map(|m| m.sent);
        let want = Err(MapError::Assert {
            proc: "main".into(),
        });
        assert_eq!(one, want, "{name}: one PE");
        assert_eq!(two, want, "{name}: two PEs");
    };
    // The uncompute reads `a`, not `b`: `t` is not proved 0 at `delocal`.
    refused(
        "wrong uncompute",
        &BUTTERFLY.replace("t -= (b * w", "t -= (a * w"),
    );
    // The uncompute is missing: `t` holds `round(b * w / 2^15)`.
    refused(
        "missing uncompute",
        &BUTTERFLY.replace(";\n    t -= (b * w + 16384) >> 15", ""),
    );
    // `delocal t = 1` asserts a value the mapper cannot prove.
    refused(
        "mismatched delocal",
        &BUTTERFLY.replace("delocal t = 0", "delocal t = 1"),
    );
}

/// A store of `scoped/crc32_byte.rc`: `ctx.reg`, `ctx.count`, `out`, the
/// slots `b`, `i`, `byte`, and `msg[0..4]` at flat cells 6 to 9.
fn crc_golden(s: &[u32]) -> Option<Vec<u32>> {
    let msg: Vec<u8> = s[6..10].iter().map(|&w| (w & 0xFF) as u8).collect();
    let sum = crc32::checksum(&msg);
    let mut want = vec![!sum, 4, sum, 0, 0, 0];
    want.extend_from_slice(&s[6..10]);
    Some(want)
}

#[test]
fn crc32_byte_example_maps_with_memory_bit_exact() {
    let (_, m) = example("scoped/crc32_byte");
    let c = wf::check(&m).expect("wf");
    let recv = [6, 7, 8, 9];
    let word = |s: &[u8]| s.iter().map(|&b| u32::from(b)).collect::<Vec<u32>>();
    // The example's own run lines pin the reference on "1234" and "abcd".
    assert_eq!(crc32::checksum(b"1234"), 0x9be3_e0a3);
    assert_eq!(crc32::checksum(b"abcd"), 0xed82_cd11);
    let lanes = vec![
        vec![word(b"1234"), word(b"abcd"), word(&[0, 0, 0, 0])],
        vec![
            word(&[0xFF; 4]),
            word(&[0x80, 0x01, 0xFE, 0x7F]),
            // Words past a byte: the kernel masks `byte & 0xFF`.
            vec![0xFFFF_FF31, 0x0000_0132, 0x8000_0033, 0x7FFF_FF34],
        ],
    ];
    let ((m1, _), (m2, _)) =
        check_one_and_two_mem("scoped/crc32_byte", &c, 4, &recv, &lanes, &crc_golden);
    assert_eq!(
        m1.sent,
        vec![0, 1, 2, 6, 7, 8, 9],
        "the slots b, i and byte stay in the PE"
    );
    pin(
        "scoped/crc32_byte",
        &m1,
        &m2,
        (&[(10, 7, 3)], 106, 966),
        (&[(5, 7, 3), (5, 0, 0)], 107, 969),
    );
    // One record per run: every record ends with clean registers and latches.
    for rec in lanes.iter().flatten() {
        let one = [vec![rec.clone()]];
        let m = map_mem(&c, 4, &recv, &one).expect("one record");
        verify_mem(
            "scoped/crc32_byte one record",
            &c,
            4,
            &recv,
            &one,
            &crc_golden,
            m,
        );
    }
}

/// One HalfSipHash SipRound on `v`.
fn sip_round(v: &mut [u32; 4]) {
    v[0] = v[0].wrapping_add(v[1]);
    v[1] = v[1].rotate_left(5) ^ v[0];
    v[0] = v[0].rotate_left(16);
    v[2] = v[2].wrapping_add(v[3]);
    v[3] = v[3].rotate_left(8) ^ v[2];
    v[0] = v[0].wrapping_add(v[3]);
    v[3] = v[3].rotate_left(7) ^ v[0];
    v[2] = v[2].wrapping_add(v[1]);
    v[1] = v[1].rotate_left(13) ^ v[2];
    v[2] = v[2].rotate_left(16);
}

/// The HalfSipHash one-block compression of `scoped/siphash_round.rc`:
/// two SipRounds over the keyed state with `msg` absorbed, `v1 ^ v3`.
fn sip_out(k0: u32, k1: u32, msg: u32) -> u32 {
    let mut v = [k0, k1, k0 ^ 0x6c79_6765, k1 ^ 0x7465_6462 ^ msg];
    sip_round(&mut v);
    sip_round(&mut v);
    v[1] ^ v[3]
}

#[test]
fn siphash_round_example_maps_bit_exact() {
    let (_, m) = example("scoped/siphash_round");
    let c = wf::check(&m).expect("wf");
    // The example's own run lines.
    assert_eq!(sip_out(0x0302_0100, 0x0706_0504, 0x0b0a_0908), 0xc6d5_2c69);
    assert_eq!(sip_out(1, 2, 3), 0x3898_05f5);
    let mut g = Lcg(44);
    let lanes = vec![
        vec![
            vec![0x0302_0100, 0x0706_0504, 0x0b0a_0908],
            vec![1, 2, 3],
            vec![0, 0, 0],
        ],
        vec![
            vec![u32::MAX, u32::MAX, u32::MAX],
            vec![g.next_u32(), g.next_u32(), g.next_u32()],
            vec![g.next_u32(), g.next_u32(), g.next_u32()],
        ],
    ];
    let golden = |s: &[u32]| {
        Some(vec![
            0,
            0,
            0,
            0,
            s[4],
            s[5],
            s[6],
            sip_out(s[4], s[5], s[6]),
            0,
            0,
        ])
    };
    let ((m1, _), (m2, _)) =
        check_one_and_two_mem("scoped/siphash_round", &c, 0, &[4, 5, 6], &lanes, &golden);
    pin(
        "scoped/siphash_round",
        &m1,
        &m2,
        (&[(10, 3, 0)], 89, 267),
        (&[(5, 2, 1), (5, 1, 2)], 111, 333),
    );
}

#[test]
fn chacha_quarter_round_inverse_example_maps_bit_exact() {
    let (_, m) = example("chacha_quarter_round_inverse");
    let c = wf::check(&m).expect("wf");
    let mut g = Lcg(8439);
    let plain: Vec<[u32; 4]> = std::iter::once(QR)
        .chain([[0; 4], [u32::MAX; 4]])
        .chain((0..3).map(|_| [g.next_u32(), g.next_u32(), g.next_u32(), g.next_u32()]))
        .collect();
    // Each record is the reference quarter round of a plaintext; the
    // inverse must give the plaintext back.
    let pairs: Vec<([u32; 4], [u32; 4])> = plain
        .iter()
        .map(|&x| {
            let (a, b, c, d) = chacha20::quarter_round(x[0], x[1], x[2], x[3]);
            ([a, b, c, d], x)
        })
        .collect();
    assert_eq!(
        pairs[0].0,
        [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb],
        "RFC 8439 §2.1.1"
    );
    let lanes: Vec<Vec<Vec<u32>>> = pairs
        .chunks(3)
        .map(|ch| ch.iter().map(|(y, _)| y.to_vec()).collect())
        .collect();
    let golden = |s: &[u32]| {
        pairs
            .iter()
            .find(|(y, _)| y.as_slice() == s)
            .map(|(_, x)| x.to_vec())
    };
    let ((m1, _), (m2, _)) = check_one_and_two_mem(
        "chacha_quarter_round_inverse",
        &c,
        0,
        &[0, 1, 2, 3],
        &lanes,
        &golden,
    );
    pin(
        "chacha_quarter_round_inverse",
        &m1,
        &m2,
        (&[(4, 0, 0)], 20, 60),
        (&[(2, 0, 1), (2, 0, 1)], 28, 84),
    );
}

#[test]
fn pid_struct_example_is_refused_with_park() {
    let (_, m) = example("scoped/pid_struct");
    let c = wf::check(&m).expect("wf");
    // Store: g.kp, g.ki, g.kd, st.integ, st.prev, 10 slots; memory:
    // setpoint[0..32] at flat cells 15..47, then meas[0] at cell 47 (of
    // 161 words). One record: Baseline A's gains, a new controller, its
    // setpoint steps and y[0] = 0.
    let recv: Vec<usize> = (0..5).chain(15..48).collect();
    let mut record = vec![32_768, 8_192, 16_384, 0, 0];
    record.extend((0..32).map(|n| if n < 16 { 16_384 } else { (-8_192i32) as u32 }));
    record.push(0);
    let lanes = [vec![record]];
    let park = Err(MapError::Unsupported(Unsupported::Park));
    assert_eq!(
        map_mem(&c, 161, &recv, &lanes).map(|m| m.sent),
        park,
        "one PE"
    );
    assert_eq!(
        map_mem_on(&c, 161, &recv, &lanes, 2).map(|m| m.sent),
        park,
        "two PEs"
    );
}

/// The CRC-32 bit step of `scoped/crc32_byte.rc` on `r`, with `poly` in
/// the arm and `cond` as the `if` condition and assertion.
fn bit_step(poly: &str, cond: &str) -> String {
    format!(
        "r x\nprocedure main\n  r ^= x;\n  for b = 0 to 7 do\n    r rotr= 1;\n    \
         if {cond} then\n      r ^= {poly}\n    else\n      skip\n    fi {cond}\n  rof"
    )
}

#[test]
fn an_arm_that_changes_the_bits_its_condition_reads_is_still_refused() {
    let lanes = [vec![vec![0x31]]];
    let mapped = |src: &str| {
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        let one = map(&c, &[1], &lanes).map(|m| m.sent);
        let two = map_mem_on(&c, 0, &[1], &lanes, 2).map(|m| m.sent);
        assert_eq!(one, two, "one PE == two PEs");
        one
    };
    let assert = Err(MapError::Assert {
        proc: "main".into(),
    });
    // POLY_LO leaves bit 31 alone: the condition keeps its value.
    assert_eq!(
        mapped(&bit_step("0x6DB88320", "r & 0x80000000")),
        Ok(vec![0, 1])
    );
    // The full reflected polynomial flips bit 31, which the condition reads.
    assert_eq!(mapped(&bit_step("0xEDB88320", "r & 0x80000000")), assert);
    // A bare condition reads every bit (and guards on `r`'s own register).
    assert_eq!(mapped(&bit_step("0x6DB88320", "r")), assert);
    // A non-literal operand may touch any bit.
    assert_eq!(mapped(&bit_step("x", "r & 0x80000000")), assert);
    // An add carries into the masked bit.
    let add =
        bit_step("0x6DB88320", "r & 0x80000000").replace("r ^= 0x6DB88320", "r += 0x6DB88320");
    assert!(add.contains("r += 0x6DB88320"), "the mutation applies");
    assert_eq!(mapped(&add), assert);
}

#[test]
fn a_loop_invariant_zero_keeps_its_pre_slice11_record_width_at_msize_zero() {
    // Issue #886: the loop-invariant pass proves `v` zero without refusing
    // on failure, so its proof stays exact at msize == 0. The trailing
    // `v += 0` breaks the mirror `v ^= x; v ^= x`, so `v` is sent, as on
    // `main` before slice 11 (9 slots); only a refused zero check trims it.
    let m = parse_rc(
        "x v\nprocedure main\n  for i = 0 to 3 do\n    v ^= x;\n    v ^= x;\n    v += 0\n  rof",
    );
    let c = wf::check(&m).expect("wf");
    let lanes = [
        vec![vec![0], vec![7], vec![u32::MAX]],
        vec![vec![0x1234_5678], vec![1], vec![42]],
    ];
    let golden = |s: &[u32]| Some(vec![s[0], 0, 0]);
    let ((m1, _), (m2, _)) =
        check_one_and_two_mem("loop_invariant_noop", &c, 0, &[0], &lanes, &golden);
    let m0 = map(&c, &[0], &lanes).expect("map");
    let m0_k2 = map_mem_on(&c, 0, &[0], &lanes, 2).expect("map_mem_on 2");
    assert_eq!(m0.plan.config, m1.plan.config, "map == map_mem(_, 0)");
    assert_eq!(m0.iteration, m1.iteration, "map iteration == map_mem(_, 0)");
    assert_eq!(m0_k2.plan.config, m2.plan.config, "K=2 config");
    assert_eq!(m0.sent, vec![0, 1], "x and v sent at msize == 0");
    assert_eq!(m2.sent, vec![0, 1], "x and v sent on K=2");
    assert_eq!(m0.iteration.len(), 9, "pre-slice-11 slot count");
}

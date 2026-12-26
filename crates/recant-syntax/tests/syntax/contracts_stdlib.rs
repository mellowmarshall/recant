//! Stdlib v0 procedure contract checks on real kernel stated runs.

use crate::cases::example;
use crate::contracts_core::{all_hold, contracted, ended, erased, holds_on_runs, subject_of};
use recant_ast::contracts::{Side, Subject, Words};
use recant_ast::lower::lower;
use recant_syntax::parse_checked;

const BITONIC: &str = "scoped/bitonic8.rc";
pub(super) const Q16: &str = "scoped/q16_sat.rc";
pub(super) const BIQUAD: &str = "scoped/iir_biquad_q14.rc";

/// A contract's procedure, `requires` clauses and `ensures` clauses.
type Counts = (&'static str, usize, usize);

const CRC: &str = "scoped/crc32_byte.rc";
const SIP: &str = "scoped/siphash_round.rc";
const FFT: &str = "scoped/fft_bfly_q15.rc";
const EKF: &str = "scoped/ekf_1d_q16.rc";

/// The Stdlib v0 contracts (#946, #976): (file, the contracts' counts).
const STDLIB: [(&str, &[Counts]); 7] = [
    (BITONIC, &[("bitonic8", 1, 8)]),
    (
        Q16,
        &[("q16_add", 2, 5), ("q16_sub", 2, 5), ("q16_mul", 2, 5)],
    ),
    (BIQUAD, &[("biquad_q14", 10, 11)]),
    (CRC, &[("crc32_byte", 0, 3)]),
    (SIP, &[("sip_round", 0, 4)]),
    (FFT, &[("main", 10, 11)]),
    (EKF, &[("kf_estimate", 4, 6), ("kf_variance", 2, 4)]),
];

#[test]
fn stdlib_clauses_are_read_then_erased() {
    for (name, procs) in STDLIB {
        let src = example(name);
        let c = contracted(name);
        let got: Vec<(&str, usize, usize)> = (c.contracts.iter())
            .map(|k| {
                let count = |s: Side| k.clauses.iter().filter(|c| c.side == s).count();
                (
                    k.proc.text.as_str(),
                    count(Side::Requires),
                    count(Side::Ensures),
                )
            })
            .collect();
        assert_eq!(got, procs, "{name}");
        let plain = parse_checked(&erased(&src)).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        assert_eq!(c.program.unspanned(), plain.unspanned(), "{name}: the tree");
        assert_eq!(lower(&c.program), lower(&plain), "{name}: the core terms");
    }
}

/// Each stated run's lanes meet `bitonic8`'s contract, and fail it with
/// the first lane past the second, or with hist past 24 bits.
#[test]
fn stated_runs_meet_the_bitonic8_contract() {
    let sub = subject_of(&contracted(BITONIC), "bitonic8");
    let runs = ended(BITONIC);
    assert!(runs.len() >= 5);
    for (start, end) in runs {
        assert!(all_hold(&sub, &start, &end), "{start:x?}");
        let mut off = end.clone();
        off[0] = end[1] + 1;
        assert!(!all_hold(&sub, &start, &off), "{off:x?}");
        let mut off = end.clone();
        off[8] |= 1 << 24;
        assert!(!all_hold(&sub, &start, &off), "{off:x?}");
    }
}

/// Each stated run's `sum`, `diff` and `prod` meet the contracts of
/// `q16_add`, `q16_sub` and `q16_mul`, and fail them with the value one bit
/// off.
#[test]
fn stated_runs_meet_the_q16_contracts() {
    let c = contracted(Q16);
    let runs = ended(Q16);
    assert!(runs.len() >= 8);
    for (k, proc) in ["q16_add", "q16_sub", "q16_mul"].into_iter().enumerate() {
        let sub = subject_of(&c, proc);
        for (start, end) in &runs {
            let entry = [start[0], start[1], 0, 0];
            let exit = [end[0], end[1], end[2 + 2 * k], end[3 + 2 * k]];
            assert!(all_hold(&sub, &entry, &exit), "{proc}: {exit:x?}");
            let off = [exit[0], exit[1], exit[2] ^ 1, exit[3]];
            assert!(!all_hold(&sub, &entry, &off), "{proc}: {off:x?}");
        }
    }
}

/// Each output sample of each stated stream meets `biquad_q14`'s contract
/// on the step's coefficients, inputs and output, and fails it with the
/// output one past the i16 range.
#[test]
fn stated_runs_meet_the_biquad_contract() {
    let c = contracted(BIQUAD);
    let sub = subject_of(&c, "biquad_q14");
    let n = c.program.vars.len();
    let runs = ended(BIQUAD);
    assert!(runs.len() >= 5);
    for (_, end) in runs {
        let (xs, ys) = (&end[n..n + 6], &end[n + 6..n + 12]);
        for i in 2..6 {
            let inputs = [xs[i], xs[i - 1], xs[i - 2], ys[i - 1], ys[i - 2]];
            let entry = [&end[..5], &inputs, &[0]].concat();
            let exit = [&end[..5], &inputs, &[ys[i]]].concat();
            assert!(all_hold(&sub, &entry, &exit), "{exit:x?}");
            let mut off = exit.clone();
            off[10] ^= 1 << 16;
            assert!(!all_hold(&sub, &entry, &off), "{off:x?}");
        }
    }
}

/// Whether `sub`'s `requires` clauses hold at `entry`, and if they do,
/// whether its `ensures` clauses hold from `entry` to `exit` (store words
/// named as the subject's last ones).
fn in_domain_holds(sub: &Subject, entry: &[u32], exit: &[u32]) -> Option<bool> {
    let names = &sub.program.vars[sub.program.vars.len() - entry.len()..];
    let at = |words| Words {
        names,
        words,
        mem: &[],
        arrays: &sub.arrays,
    };
    let (entry, exit) = (at(entry), at(exit));
    let side = |s: Side| sub.clauses.iter().filter(move |k| k.side == s);
    let req = side(Side::Requires).all(|k| k.holds(&entry, &exit) == Some(true));
    req.then(|| side(Side::Ensures).all(|k| k.holds(&entry, &exit) == Some(true)))
}

/// The template words of `proc`'s contract in `name`.
fn template_words(name: &str, proc: &str) -> Vec<String> {
    let c = contracted(name);
    let sub = subject_of(&c, proc);
    let n = c.program.vars.len();
    (sub.program.vars[n..].iter())
        .map(|v| v.text.clone())
        .collect()
}

/// The eight bit steps of `crc32_byte`, as its body runs them.
fn crc_byte(reg: u32, byte: u32) -> u32 {
    let mut r = reg ^ (byte & 0xFF);
    for _ in 0..8 {
        r = if r & 1 == 1 {
            (r >> 1) ^ 0xEDB8_8320
        } else {
            r >> 1
        };
    }
    r
}

/// Each call of `crc32_byte` on the stated messages meets its contract
/// (the Sarwate table form) and fails it with the register one bit off;
/// the calls end at the stated register and count.
#[test]
fn stated_runs_meet_the_crc32_byte_contract() {
    let c = contracted(CRC);
    let sub = subject_of(&c, "crc32_byte");
    assert_eq!(
        template_words(CRC, "crc32_byte"),
        ["st__reg", "st__count", "byte_1"]
    );
    let n = c.program.vars.len();
    let runs = ended(CRC);
    assert_eq!(runs.len(), 2);
    for (start, end) in runs {
        let (mut reg, mut count) = (0xFFFF_FFFF, 0);
        for &byte in &start[n..n + 4] {
            let next = crc_byte(reg, byte);
            let (entry, exit) = ([reg, count, byte], [next, count + 1, byte]);
            assert_eq!(in_domain_holds(&sub, &entry, &exit), Some(true));
            for bit in [0, 31] {
                let off = [next ^ 1 << bit, count + 1, byte];
                assert_eq!(in_domain_holds(&sub, &entry, &off), Some(false));
            }
            (reg, count) = (next, count + 1);
        }
        assert_eq!([reg, count], end[..2], "the stated register and count");
    }
}

/// One SipRound on (v0, v1, v2, v3).
fn sip_round(v: [u32; 4]) -> [u32; 4] {
    let [mut v0, mut v1, mut v2, mut v3] = v;
    v0 = v0.wrapping_add(v1);
    v1 = v1.rotate_left(5) ^ v0;
    v0 = v0.rotate_left(16);
    v2 = v2.wrapping_add(v3);
    v3 = v3.rotate_left(8) ^ v2;
    v0 = v0.wrapping_add(v3);
    v3 = v3.rotate_left(7) ^ v0;
    v2 = v2.wrapping_add(v1);
    v1 = v1.rotate_left(13) ^ v2;
    v2 = v2.rotate_left(16);
    [v0, v1, v2, v3]
}

/// Each of the two rounds of each stated compression meets `sip_round`'s
/// contract (the inverse round) and fails it with any exit word one bit
/// off; the rounds give the stated digest word.
#[test]
fn stated_runs_meet_the_sip_round_contract() {
    let sub = subject_of(&contracted(SIP), "sip_round");
    assert_eq!(
        template_words(SIP, "sip_round"),
        ["s__v0", "s__v1", "s__v2", "s__v3"]
    );
    let runs = ended(SIP);
    assert_eq!(runs.len(), 2);
    for (start, end) in runs {
        let [k0, k1, msg] = [start[4], start[5], start[6]];
        let mut v = [k0, k1, k0 ^ 0x6c79_6765, k1 ^ 0x7465_6462 ^ msg];
        for _ in 0..2 {
            let next = sip_round(v);
            assert_eq!(in_domain_holds(&sub, &v, &next), Some(true));
            for w in 0..4 {
                let mut off = next;
                off[w] ^= 1 << (7 * w);
                assert_eq!(in_domain_holds(&sub, &v, &off), Some(false), "{w}");
            }
            v = next;
        }
        assert_eq!(v[1] ^ v[3], end[7], "the stated digest word");
    }
}

/// Each stated butterfly meets `main`'s contract and fails it with an
/// input changed or an output past the Q15 range.
#[test]
fn stated_runs_meet_the_butterfly_contract() {
    holds_on_runs(FFT, 0);
    let c = contracted(FFT);
    let sub = subject_of(&c, "main");
    let names = &c.program.vars;
    let runs = ended(FFT);
    assert_eq!(runs.len(), 4);
    for (start, end) in runs {
        let at = |words: &[u32]| -> bool {
            let w = |words| Words {
                names,
                words,
                mem: &[],
                arrays: &sub.arrays,
            };
            let (entry, exit) = (w(&start), w(words));
            (sub.clauses.iter()).all(|k| k.holds(&entry, &exit) == Some(true))
        };
        let holds = |exit: &[u32]| at(exit);
        assert!(holds(&end), "{end:?}");
        for w in 6..10 {
            let mut off = end.clone();
            off[w] ^= 1 << 16;
            assert!(!holds(&off), "output {w} past the Q15 range");
        }
    }
}

/// The steady-state gain, 1 - K, the process noise and K^2 R of
/// `ekf_1d_q16.rc`, in Q16.16.
const EKF_K: i64 = 14464;
const EKF_OMK: u64 = 51072;
const EKF_Q: u32 = 1024;
const EKF_KKR: u32 = 798;

/// One Kalman step on Q16.16 words: the next (x, p) from (x, p, u, z).
fn ekf_step(x: u32, p: u32, u: u32, z: u32) -> (u32, u32) {
    let xp = x.wrapping_add(u);
    let nu = i64::from(z.wrapping_sub(xp) as i32);
    let nx = xp.wrapping_add(((EKF_K * nu) >> 16) as u32);
    let mulq = |v: u32| ((EKF_OMK * u64::from(v)) >> 16) as u32;
    let np = mulq(mulq(p.wrapping_add(EKF_Q))).wrapping_add(EKF_KKR);
    (nx, np)
}

/// Each step of each stated stream is the Q16.16 Kalman step, and, in
/// the contracts' domain (every step but the boundary stream's second,
/// from x = -10960.0), meets the contracts of `kf_estimate` and
/// `kf_variance`, which fail with the next estimate's sign bit or the
/// next variance's bit 30 flipped.
#[test]
fn stated_runs_meet_the_ekf_contracts() {
    let c = contracted(EKF);
    let est = subject_of(&c, "kf_estimate");
    let var = subject_of(&c, "kf_variance");
    assert_eq!(
        template_words(EKF, "kf_estimate"),
        ["x", "u_1", "z_1", "nx"]
    );
    assert_eq!(template_words(EKF, "kf_variance"), ["p", "np"]);
    let n = c.program.vars.len();
    let runs = ended(EKF);
    assert_eq!(runs.len(), 5);
    let (mut estimates, mut variances) = (0, 0);
    for (_, end) in runs {
        let m = &end[n..];
        let (xs, ps, us, zs) = (&m[..13], &m[13..26], &m[26..38], &m[38..50]);
        for i in 0..12 {
            let (x, p, u, z) = (xs[i], ps[i], us[i], zs[i]);
            let (nx, np) = (xs[i + 1], ps[i + 1]);
            assert_eq!(ekf_step(x, p, u, z), (nx, np), "step {i}");
            let entry = [x, u, z, 0];
            if let Some(ok) = in_domain_holds(&est, &entry, &[x, u, z, nx]) {
                assert!(ok, "step {i}: {entry:x?} -> {nx:x}");
                let off = [x, u, z, nx ^ 1 << 31];
                assert_eq!(in_domain_holds(&est, &entry, &off), Some(false));
                estimates += 1;
            }
            let held = in_domain_holds(&var, &[p, 0], &[p, np]);
            assert_eq!(held, Some(true), "step {i}: {p} -> {np}");
            let off = in_domain_holds(&var, &[p, 0], &[p, np ^ 1 << 30]);
            assert_eq!(off, Some(false));
            variances += 1;
        }
    }
    assert_eq!(variances, 60, "every step's variance is in the domain");
    assert_eq!(estimates, 59, "the steps in the estimate's domain");
}

//! `--store` on a lifted function whose parameter array is a mixed-width
//! struct (#781, src/profile_lifted.rs): each word is cut to its own
//! field's width, not to the array's narrowest access. On the real RV32IM
//! `recant_workloads::pid::PidQ15::step` (`&mut PidQ15` at a 16-bit slot
//! stride), a 17-bit `kp`, an integrator whose low word passes 16 bits and
//! a negative integrator (high word `0xffff_ffff`) go in whole, and
//! `profile --lift` ends both runs (R-MIR and PISA-T) at native `step`.

use crate::support::{Temp, recant};
use recant_ast::runs::{Outcome, outcome};
use recant_cli::exit::Exit;
use recant_workloads::pid::{GainsQ16, PidQ15};

#[path = "../../../recant-lift/tests/support/pid_step_ir.rs"]
mod pid_step_ir;

/// `pid.rs`'s RV32IM IR (no debug info), as the lifter's tests compile it.
fn pid_ir() -> String {
    pid_step_ir::compile_workloads(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), 0)
}

/// A 16-bit value as its slot word.
fn half(v: i16) -> u32 {
    u32::from(v as u16)
}

/// The 16 data-memory slots of a `PidQ15` (`repr(Rust)`, 2-byte slots):
/// `integ` at 0 and 2, the gains at 4, 6, 8, the limits at 10 and 11,
/// `prev_meas` (tag, value) at 12 and 13.
fn slots(g: GainsQ16, (lo, hi): (i16, i16), integ: i64, prev: Option<i16>) -> [u32; 16] {
    let mut m = [0u32; 16];
    (m[0], m[2]) = (integ as u32, (integ >> 32) as u32);
    (m[4], m[6], m[8]) = (g.kp as u32, g.ki as u32, g.kd as u32);
    (m[10], m[11]) = (half(lo), half(hi));
    (m[12], m[13]) = (u32::from(prev.is_some()), prev.map_or(0, half));
    m
}

/// One case: the controller's state, built natively by `warm` steps of a
/// closed loop, and the step to take from it.
struct Case {
    what: &'static str,
    gains: GainsQ16,
    warm: &'static [(i16, i16)],
    step: (i16, i16),
}

const BASE: GainsQ16 = GainsQ16 {
    kp: 32_768,
    ki: 8_192,
    kd: 16_384,
};

/// `profile --lift step` from each case's state: both runs end at native
/// `step`'s `u` and state, and the inputs the old cut lost are in play.
#[test]
#[ignore = "audit: lifted workloads rustc LLVM IR compilation"]
fn mixed_width_store_words_keep_their_field_widths() {
    let ir_text = pid_ir();
    let sym = pid_step_ir::step_symbol(&ir_text);
    let l = recant_lift::lift(&ir_text, &sym).expect("PidQ15::step lifts");
    let w = l.memory.as_ref().expect("PidQ15 in data memory");
    assert_eq!(
        (w.memory.arrays.len(), w.memory.arrays[0].width, w.msize()),
        (1, 16, 16)
    );
    let u_at = w.var(&l, l.outputs[0]).expect("u is a variable");
    let mem_at = w.module.vars.len() + w.memory.arrays[0].base as usize;
    let ir = Temp::with("pid.ll", &ir_text);
    let file = ir.path().to_str().expect("UTF-8 path");
    let range = (i16::MIN, i16::MAX);
    let cases = [
        Case {
            what: "kp = 0x10000 (17 bits)",
            gains: GainsQ16 {
                kp: 0x1_0000,
                ..BASE
            },
            warm: &[],
            step: (16_384, 0),
        },
        Case {
            what: "integ low word past 16 bits",
            gains: BASE,
            warm: &[(16_384, 0)],
            step: (16_384, 2_048),
        },
        Case {
            what: "negative integ (high word 0xffff_ffff)",
            gains: BASE,
            warm: &[(-16_384, 0), (-16_384, -2_048)],
            step: (-16_384, -4_000),
        },
    ];
    for c in &cases {
        let mut native = PidQ15::new(c.gains, range.0, range.1);
        let mut prev = None;
        for &(r, y) in c.warm {
            native.step(r, y);
            prev = Some(y);
        }
        let start = slots(c.gains, range, native.integrator(), prev);
        let integ = native.integrator();
        match c.warm.len() {
            0 => assert!(c.gains.kp > 0xffff, "{}", c.what),
            1 => assert!(integ > 0xffff, "{}: {integ}", c.what),
            _ => assert!(integ < 0 && start[0] > 0xffff, "{}: {integ}", c.what),
        }
        let (r, y) = c.step;
        let want_u = native.step(r, y);
        let want = slots(c.gains, range, native.integrator(), Some(y));
        let mut store = vec![half(r), half(y)];
        store.extend(start);
        let words: Vec<String> = store.iter().map(u32::to_string).collect();
        let args = ["profile", file, "--lift", &sym, "--store", &words.join(",")];
        let ran = recant(&args);
        assert_eq!(ran.code, Exit::Ok, "{}: {ran:?}", c.what);
        for level in ["R-MIR", "PISA-T"] {
            let prefix = format!("{level} outcome: ");
            let line = ran
                .out
                .lines()
                .find_map(|x| x.strip_prefix(prefix.as_str()))
                .unwrap_or_else(|| panic!("{}: no {level} outcome: {}", c.what, ran.out));
            let Ok(Outcome::Ok(ws)) = outcome(line) else {
                panic!("{}: {level} did not finish: {line}", c.what);
            };
            let u = ws[u_at] as u16 as i16;
            assert_eq!(u, want_u, "{}: {level} u", c.what);
            assert_eq!(ws[mem_at..mem_at + 16], want, "{}: {level} state", c.what);
        }
    }
}

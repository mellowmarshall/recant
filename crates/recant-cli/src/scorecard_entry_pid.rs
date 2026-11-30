//! The whole-entry profile of `pid::PidQ15::step` on Baseline A's exact
//! `pid` input (#781): the controller with Baseline A's gains and output
//! range, in closed loop with Baseline A's first-order plant, one call per
//! sample of the 32-sample run. The 16 data-memory slots of `&mut PidQ15`
//! chain from each call into the next; the plant runs between calls, as in
//! the firmware. Each call must give the same `u[n]` and state on R-MIR and
//! PISA-T, `u[n]` must be the native output (a test pins the table to
//! native `step`), and the run must end at the native integrator.

use crate::profile::Level;
use crate::scorecard_entry::{Call, Totals, outcome_words};
use crate::scorecard_types::EntryShape;

/// The gains Kp, Ki, Kd of Baseline A's `pid` workload, Q16.16
/// (`crates/recant-baseline/firmware/src/suite/control.rs`; a test pins
/// the copies equal).
pub(crate) const PID_GAINS_Q16: [i32; 3] = [32_768, 8_192, 16_384];
/// The output range, Q15.
pub(crate) const PID_OUTPUT: (i16, i16) = (-32_768, 32_767);
/// The setpoint, Q15: from sample `n` on, the value.
pub(crate) const PID_SETPOINTS: [(usize, i16); 2] = [(0, 16_384), (16, -8_192)];
/// The plant: `y[n+1] = y[n] + (u[n] - y[n]) >> PID_PLANT_SHIFT`.
pub(crate) const PID_PLANT_SHIFT: u32 = 3;
/// The samples the loop runs.
pub(crate) const PID_SAMPLES: usize = 32;

/// The native `u[n]` of each sample (a test pins it to native `step`).
pub(crate) const BASELINE_A_PID_OUTPUTS: [i16; PID_SAMPLES] = [
    8_192, 9_472, 10_856, 12_085, 13_176, 14_133, 14_965, 15_681, 16_288, 16_795, 17_212, 17_548,
    17_810, 18_007, 18_148, 18_237, 5_997, 4_088, 1_993, 104, -1_596, -3_113, -4_455, -5_629,
    -6_646, -7_519, -8_255, -8_869, -9_371, -9_771, -10_081, -10_311,
];

/// The native integrator after the last sample, in units of 2^-31.
pub(crate) const BASELINE_A_PID_FINAL_INTEG: i64 = -583_499_776;

/// `PidQ15::step(&mut self, setpoint: i16, measurement: i16) -> i16`
/// lifted whole and called once per sample of Baseline A's closed loop.
pub(crate) struct PidClosedLoop {
    /// Kp, Ki, Kd, Q16.16.
    pub(crate) gains_q16: [i32; 3],
    /// The output range `(u_min, u_max)`, Q15.
    pub(crate) output: (i16, i16),
    /// The setpoint steps: from sample `n` on, the value.
    pub(crate) setpoints: &'static [(usize, i16)],
    /// The plant's shift.
    pub(crate) plant_shift: u32,
    /// The native `u[n]` of each sample, in order.
    pub(crate) outputs: &'static [i16],
    /// The native integrator after the last sample.
    pub(crate) final_integ: i64,
}

impl PidClosedLoop {
    /// The setpoint of sample `n`.
    pub(crate) fn setpoint(&self, n: usize) -> i16 {
        self.setpoints
            .iter()
            .rev()
            .find(|&&(from, _)| n >= from)
            .map_or(0, |&(_, r)| r)
    }

    /// The plant's next measurement after output `u` at measurement `y`.
    pub(crate) fn plant(&self, u: i16, y: i16) -> i16 {
        let step = (i32::from(u) - i32::from(y)) >> self.plant_shift;
        (i32::from(y) + step) as i16
    }
}

/// The touched words of `repr(Rust)` `PidQ15` at a 16-bit slot stride:
/// `(slot, width, stored)`. `integ` (`i64`, two words), the gains (`i32`),
/// `out_min` and `out_max` (`i16`), and `prev_meas` (`Option<i16>`: tag,
/// then value).
const PID_WORDS: [(u32, u32, bool); 9] = [
    (0, 32, true),
    (2, 32, true),
    (4, 32, false),
    (6, 32, false),
    (8, 32, false),
    (10, 16, false),
    (11, 16, false),
    (12, 16, true),
    (13, 16, true),
];

/// The slots of the gains and the output range, which `step` only reads.
const READ_ONLY: [usize; 5] = [4, 6, 8, 10, 11];

/// A 16-bit value as its slot word.
pub(crate) fn half(v: i16) -> u32 {
    u32::from(v as u16)
}

/// The integrator held in slots 0 (low) and 2 (high).
pub(crate) fn integ_of(mem: &[u32]) -> i64 {
    ((u64::from(mem[2]) << 32) | u64::from(mem[0])) as i64
}

/// The data-memory slot of `PidQ15`'s first word in a run's words, after
/// checking the lifted layout is [`PID_WORDS`].
pub(crate) fn layout(name: &str, lifted: &recant_lift::Lifted) -> Result<usize, String> {
    let w = lifted
        .memory
        .as_ref()
        .ok_or_else(|| format!("whole entry `{name}`: no wrapped data memory"))?;
    let arrays: Vec<(u32, u32, bool)> = w
        .memory
        .arrays
        .iter()
        .map(|a| (a.bytes, a.width, a.init.is_none()))
        .collect();
    let words: Vec<(u32, u32, bool)> = w
        .memory
        .words
        .iter()
        .map(|x| (x.index, x.width, x.stored))
        .collect();
    let ints = lifted.inputs.len() - w.inputs.len();
    if w.msize() != 16
        || arrays != [(32, 16, true)]
        || words != PID_WORDS
        || ints != 2
        || lifted.outputs.is_empty()
    {
        return Err(format!(
            "whole entry `{name}`: `PidQ15` layout changed (msize {}, arrays {arrays:?}, \
             words {words:?}, {ints} integer inputs), not one 32-byte struct at a \
             16-bit stride with words {PID_WORDS:?}",
            w.msize()
        ));
    }
    Ok(w.module.vars.len() + w.memory.arrays[0].base as usize)
}

/// The `PidQ15` words before the first sample: `pc`'s gains and output
/// range, a zero integrator and no previous measurement.
pub(crate) fn initial_mem(pc: &PidClosedLoop) -> [u32; 16] {
    let [kp, ki, kd] = pc.gains_q16;
    let mut mem = [0u32; 16];
    (mem[4], mem[6], mem[8]) = (kp as u32, ki as u32, kd as u32);
    (mem[10], mem[11]) = (half(pc.output.0), half(pc.output.1));
    mem
}

/// Check one step of entry `name` from `mem` at measurement `y` (`what`
/// names it): `u_word` is the native `want`, the gains and limits stay in
/// `next`, and `next` holds `prev_meas = Some(y)`.
pub(crate) fn check_step(
    name: &str,
    what: &str,
    (want, y): (i16, i16),
    mem: &[u32; 16],
    (u_word, next): (u32, &[u32; 16]),
) -> Result<(), String> {
    if u_word != half(want) {
        let u = u_word as u16 as i16;
        return Err(format!(
            "whole entry `{name}` {what}: u = {u} ({u_word:#x}), not the native {want}"
        ));
    }
    if let Some(&s) = READ_ONLY.iter().find(|&&s| next[s] != mem[s]) {
        return Err(format!(
            "whole entry `{name}` {what}: read-only slot {s} changed"
        ));
    }
    if (next[12], next[13]) != (1, half(y)) {
        return Err(format!(
            "whole entry `{name}` {what}: `prev_meas` is ({}, {:#x}), not Some({y})",
            next[12], next[13]
        ));
    }
    Ok(())
}

/// Check the integrator of `mem` after the last sample is `pc`'s native one.
pub(crate) fn check_integ(name: &str, pc: &PidClosedLoop, mem: &[u32]) -> Result<i64, String> {
    let integ = integ_of(mem);
    if integ != pc.final_integ {
        return Err(format!(
            "whole entry `{name}`: the integrator ends at {integ}, not the native {}",
            pc.final_integ
        ));
    }
    Ok(integ)
}

/// Profile `step` on every sample of `pc`'s closed loop, chaining the
/// controller state: R-MIR and PISA-T agree on `u[n]` and the state after
/// each step, `u[n]` is the native output, the gains and limits stay, the
/// state holds `y[n]`, and the run ends at the native integrator.
pub(crate) fn profile_pid(pc: &PidClosedLoop, call: &mut Call<'_>) -> Result<Totals, String> {
    let (name, lifted) = (call.name, call.lifted);
    let mem_at = layout(name, lifted)?;
    let w = lifted.memory.as_ref().expect("checked by layout");
    let u_at = w
        .var(lifted, lifted.outputs[0])
        .ok_or_else(|| format!("whole entry `{name}`: the result word dropped"))?;
    let mut mem = initial_mem(pc);
    let samples = pc.outputs.len();
    let mut totals = Totals::new(EntryShape::FixedStruct, Vec::new(), Some(samples));
    let mut y = 0i16;
    for (n, &want) in pc.outputs.iter().enumerate() {
        let r = pc.setpoint(n);
        let what = format!("at sample {n}");
        let mut store = vec![half(r), half(y)];
        store.extend(mem);
        let an = call.run(store, &what)?;
        let state = |l: &Level| -> Option<(u32, [u32; 16])> {
            let ws = outcome_words(&l.outcome)?;
            Some((
                *ws.get(u_at)?,
                ws.get(mem_at..mem_at + 16)?.try_into().ok()?,
            ))
        };
        let (rmir, pisa) = (state(&an.profile.rmir), state(&an.profile.pisa));
        let (u_word, next) = match (rmir, pisa) {
            (Some(a), Some(b)) if a == b => a,
            _ => {
                return Err(format!(
                    "whole entry `{name}` {what}: R-MIR {rmir:x?} and PISA-T {pisa:x?} differ"
                ));
            }
        };
        check_step(name, &what, (want, y), &mem, (u_word, &next))?;
        mem = next;
        y = pc.plant(u_word as u16 as i16, y);
        totals.add(an);
    }
    check_integ(name, pc, &mem)?;
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{BEACHHEAD, EntryProfileSpec};
    use recant_workloads::pid::{GainsQ16, PidQ15};

    #[test]
    fn pid_entry_input_matches_firmware_and_native_step() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/control.rs");
        for line in [
            "pub const PID_GAINS_Q16: [i32; 3] = [32_768, 8_192, 16_384];",
            "pub const PID_OUTPUT: (i16, i16) = (-32_768, 32_767);",
            "pub const PID_SETPOINTS: [(usize, i16); 2] = [(0, 16_384), (16, -8_192)];",
            "pub const PID_PLANT_SHIFT: u32 = 3;",
            "pub const PID_SAMPLES: usize = 32;",
            ".find(|&&(from, _)| n >= from)",
            ".map_or(0, |&(_, r)| r)",
            "let u = c.step(black_box(setpoint(n)), y);",
            "let step = (i32::from(u) - i32::from(y)) >> PID_PLANT_SHIFT;",
            "y = (i32::from(y) + step) as i16;",
        ] {
            assert!(firmware.contains(line), "Baseline A pid drifted: {line}");
        }
        let w = BEACHHEAD.iter().find(|w| w.name == "pid").expect("pid");
        let p = &w.entry_profile.as_ref().expect("entry profile").profile;
        let EntryProfileSpec::PidClosedLoop(pc) = p else {
            panic!("pid is a closed-loop entry");
        };
        assert_eq!(pc.gains_q16, PID_GAINS_Q16);
        assert_eq!(pc.output, PID_OUTPUT);
        assert_eq!(pc.setpoints, PID_SETPOINTS);
        assert_eq!(pc.plant_shift, PID_PLANT_SHIFT);
        assert_eq!(pc.outputs, BASELINE_A_PID_OUTPUTS);
        assert_eq!(pc.final_integ, BASELINE_A_PID_FINAL_INTEG);
        let [kp, ki, kd] = PID_GAINS_Q16;
        let (lo, hi) = PID_OUTPUT;
        let mut c = PidQ15::new(GainsQ16 { kp, ki, kd }, lo, hi);
        let mut y = 0i16;
        let mut us = Vec::with_capacity(PID_SAMPLES);
        for n in 0..PID_SAMPLES {
            let u = c.step(pc.setpoint(n), y);
            let step = (i32::from(u) - i32::from(y)) >> PID_PLANT_SHIFT;
            assert_eq!(pc.plant(u, y), (i32::from(y) + step) as i16);
            y = (i32::from(y) + step) as i16;
            us.push(u);
        }
        assert_eq!(us, BASELINE_A_PID_OUTPUTS);
        assert_eq!(c.integrator(), BASELINE_A_PID_FINAL_INTEG);
        // the chained integrator spans both words: its high word is all ones
        let mem = [
            BASELINE_A_PID_FINAL_INTEG as u32,
            0,
            (BASELINE_A_PID_FINAL_INTEG >> 32) as u32,
        ];
        assert_eq!((mem[2], mem[0] > 0xffff), (0xffff_ffff, true));
        assert_eq!(integ_of(&mem), BASELINE_A_PID_FINAL_INTEG);
        let mem = [0x1234_5678u32, 0, 0xffff_ffff];
        assert_eq!(integ_of(&mem), 0xffff_ffff_1234_5678u64 as i64);
        assert_eq!(half(-1), 0xffff);
    }
}

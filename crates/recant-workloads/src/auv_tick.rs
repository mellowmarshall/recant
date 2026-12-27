//! One control tick of the AUV and drone app (#46, #2187): the
//! range-bearing EKF of [`ekf_q16`](crate::ekf_q16) and a cascaded
//! [`pid`](crate::pid) controller for each of the two horizontal axes. It
//! is the golden model of `spec/apps/auv_nav_tick.rc`.
//!
//! # The tick
//!
//! 1. [`EkfQ16::predict`], then [`EkfQ16::update`] with the measurement
//!    `z = [range, bearing]`. An error leaves the state unchanged (module
//!    docs of `ekf_q16`), and the tick goes on.
//! 2. For each axis `a` (0 is x, 1 is y), on the filter state `x` after
//!    the update and the position setpoint `s`:
//!    the position loop gives the velocity setpoint
//!    `v = pos[a].step(q15_of(s[a], POS_SHIFT), q15_of(x[a], POS_SHIFT))`,
//!    and the velocity loop gives the thrust command
//!    `u[a] = vel[a].step(v, q15_of(x[2 + a], VEL_SHIFT))`.
//!
//! # From Q16.16 to Q15
//!
//! A controller signal is Q15: the value `s` stands for `s / 2^15` of the
//! full scale. [`q15_of`] gives the signal of a Q16.16 value `v` with the
//! shift `k`: `floor((v + 2^(k - 1)) / 2^k)`, rounded half up, then
//! saturated (not wrapped) to `-32768..=32767`. A position (m) uses
//! [`POS_SHIFT`] = 8, so the full scale is 128 m and one unit is
//! 1/256 m. A velocity (m/s) uses [`VEL_SHIFT`] = 4, so the full scale is
//! 8 m/s and one unit is 1/4096 m/s. The velocity setpoint of a position
//! loop is in the units of the velocity signal.

use crate::ekf_q16::{EkfQ16, RangeBearingQ16};
use crate::pid::{GainsQ16, PidQ15};
use crate::q16::Q16Error;

/// The shift from a Q16.16 position (m) to its Q15 signal.
pub const POS_SHIFT: u32 = 8;

/// The shift from a Q16.16 velocity (m/s) to its Q15 signal.
pub const VEL_SHIFT: u32 = 4;

/// The Q15 signal of the Q16.16 value `v`: `floor((v + 2^(shift - 1)) /
/// 2^shift)`, saturated to `-32768..=32767`. `shift` is 1 to 31.
pub fn q15_of(v: i32, shift: u32) -> i16 {
    ((i64::from(v) + (1 << (shift - 1))) >> shift).clamp(-32768, 32767) as i16
}

/// The status word of an EKF result: 0 for success, 1 for
/// [`Q16Error::Overflow`], 2 for [`Q16Error::DivisionByZero`] and 3 for
/// [`Q16Error::NotPositiveDefinite`].
pub fn status(r: Result<(), Q16Error>) -> u32 {
    match r {
        Ok(()) => 0,
        Err(Q16Error::Overflow) => 1,
        Err(Q16Error::DivisionByZero) => 2,
        Err(Q16Error::NotPositiveDefinite) => 3,
    }
}

/// The gains and the output range of one controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loop {
    /// The Q16.16 gains, per sample.
    pub gains: GainsQ16,
    /// The lowest output (Q15).
    pub out_min: i16,
    /// The highest output (Q15).
    pub out_max: i16,
}

impl Loop {
    fn controller(&self) -> PidQ15 {
        PidQ15::new(self.gains, self.out_min, self.out_max)
    }
}

/// What one tick sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickOut {
    /// The thrust commands of the x and y axes (Q15).
    pub thrust: [i16; 2],
    /// The status of the prediction (see [`status`]).
    pub predict: u32,
    /// The status of the update (see [`status`]).
    pub update: u32,
    /// The kind of the update: 0 no measurement update (or an error), 1
    /// the range alone, 2 the range and the bearing.
    pub kind: u32,
}

/// The state of the tick: the filter, its model and the four controllers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuvTick {
    /// The filter.
    pub ekf: EkfQ16,
    /// The model of the filter.
    pub model: RangeBearingQ16,
    /// The position loops of the x and y axes.
    pub pos: [PidQ15; 2],
    /// The velocity loops of the x and y axes.
    pub vel: [PidQ15; 2],
    /// The last measurement of each controller (position x, position y,
    /// velocity x, velocity y), `None` before the first tick.
    pub last: [Option<i16>; 4],
}

impl AuvTick {
    /// A tick state with the filter `ekf`, its model `model` and new
    /// controllers: `pos` for both position loops, `vel` for both velocity
    /// loops.
    pub fn new(ekf: EkfQ16, model: RangeBearingQ16, pos: Loop, vel: Loop) -> Self {
        Self {
            ekf,
            model,
            pos: [pos.controller(), pos.controller()],
            vel: [vel.controller(), vel.controller()],
            last: [None; 4],
        }
    }

    /// One tick (module docs) with the measurement `z = [range, bearing]`
    /// and the position setpoint `setpoint`, all Q16.16.
    pub fn tick(&mut self, z: [i32; 2], setpoint: [i32; 2]) -> TickOut {
        let predict = status(self.ekf.predict(&self.model));
        let (update, kind) = self.measure(z);
        TickOut {
            thrust: self.control(setpoint),
            predict,
            update,
            kind,
        }
    }

    pub(crate) fn measure(&mut self, z: [i32; 2]) -> (u32, u32) {
        match self.ekf.update(&self.model, &z) {
            Ok(u) => (0, u32::from(u.range_used) + u32::from(u.bearing_used)),
            Err(e) => (status(Err(e)), 0),
        }
    }

    pub(crate) fn control(&mut self, setpoint: [i32; 2]) -> [i16; 2] {
        let mut thrust = [0; 2];
        for (a, t) in thrust.iter_mut().enumerate() {
            let pos = q15_of(self.ekf.x[a], POS_SHIFT);
            let vel = q15_of(self.ekf.x[2 + a], VEL_SHIFT);
            let v = self.pos[a].step(q15_of(setpoint[a], POS_SHIFT), pos);
            *t = self.vel[a].step(v, vel);
            self.last[a] = Some(pos);
            self.last[2 + a] = Some(vel);
        }
        thrust
    }
}

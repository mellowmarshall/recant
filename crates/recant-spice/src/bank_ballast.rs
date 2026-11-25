//! The FinFET-switched ballast of the 8-phase block (issue #724; #18's
//! model ballast: [`crate::bank_lock_ballast`]; the deck:
//! [`crate::bank_ballast_deck`]).
//!
//! **The trace.** The rail load of each cycle is #18's map of a recorded
//! PISA-T class trace ([`crate::bank_trace::loads`]) at [`End::Lo`] (three
//! distinct loads: forward/uncompute, memory and control): the lifted suite
//! kernel `gcd(12, 18)`, #18's main trace, stored in [`TRACE`]: a frozen
//! fixture, versioned with its SHA-256 and step count in
//! tests/data/bank_traces.tsv ([`crate::bank_traces`], issue #798;
//! recant-cli's `bank` test checks the file against that row).
//! Its first cycles are a run's cycles; cycle −1 repeats cycle 0 (as the
//! block's waves do).
//!
//! **The plan.** #18's [`Ballast::plan`] at a step of [`STEP`] stages gives
//! each cycle's ballast code `b_c = round((C_hi − C_c) / lsb)` and the
//! groups' width `bits`. The swing `G_p = (2^bits − 1) lsb` is taken out of
//! each rail's R–C rest ([`FinBallast::rails`]: `C_rest = C_REF − R C_blk −
//! G_p`, same stage time constant) and put back as `bits` complementary
//! pairs of switched groups: bit `b`'s **data** group (`2^b` steps of
//! stages, on when bit `b` of the data code `d_c = 2^bits − 1 − b_c` is
//! set) and its **ballast** group (the same size, on when it is clear). In
//! every cycle exactly one group of each pair is on, so the switched
//! capacitance is `G_p` and the rail's total is `C_REF`, as in #18's model;
//! what remains is the switches' real `R_on`, their parasitics and their
//! switching.
//!
//! **The switches.** Each group is a series `R` (the stage's own
//! `τ / C_group`), its capacitor and a ground-side ASAP7 SRAM NMOS (the
//! pick's 1-fin device, BSIM-CMG) sized by #301's conductance rule
//! ([`crate::lal2_enable`]): its conductance equals that of the stages it
//! feeds, `nfin = ⌈n_stages · R_on,fin / R_stage⌉` ([`fins`], with
//! [`R_ON_FIN`] the measured TT switch and `R_stage = τ / c` the stage's
//! T-gate). An on group's time constant is then about twice the stage's.
//! Each switch's gate driver has the output resistance that charges its
//! gate in [`TAU_GATE`] ([`Group::r_gate`], with the estimate [`C_GG_FIN`]).
//!
//! **A calibrated start** (issue #729, [`FinBallast::cal`]): with the
//! switched groups' measured draw on the target wave
//! ([`crate::bank_ballast_cal`]: effective capacitance `c_eff`, harmonics
//! `i_k`), each rest gives up `c_eff` instead of `G_p` and the start drive
//! feeds what the groups really draw: per odd harmonic
//! `j_k += (Y_rest'(kω) − Y_rest(kω)) V_k + i_k` (`Y` the R–C rest's
//! admittance before and after), and a trapped rail's even start
//! `+= −i_k / Y_rail(kω)` (as [`crate::bank_phases::rails`] starts the
//! block's even draw, approximating the rail's even-harmonic admittance at
//! `C_REF` with `old.tau == stage.tau`; the ballast `R_on` residual against
//! the traps' motional admittance is negligible). Because every ballast
//! group is AC-coupled through `Cbl`, its steady-state DC current is zero,
//! so `drive.dc` is left unchanged (the cycle-2 `i_0` is a start-state
//! off-switch leakage transient). An ideal R–C ballast of `c_eff` at
//! `rest.tau` leaves the drive and even start as they were.

use crate::bank::Design;
use crate::bank_ballast_cal::BallastCal;
use crate::bank_cosim_coupled::Banked;
use crate::bank_even::{self as be, EVENS};
use crate::bank_lock_ballast::Ballast;
use crate::bank_trace::{End, Stage, loads};
use crate::devices::Device;

/// The frozen class trace (module notes), one class per line.
pub const TRACE: &str = include_str!("../tests/data/bank_trace_gcd.txt");

/// The plan's step, stages: its binary groups fit every phase's rest.
pub const STEP: u32 = 32;

/// The end of the class costs' ranges the plan reads.
pub const END: End = End::Lo;

/// The measured on-resistance of one fin of the `TT 25 °C, 0.70 V`
/// `nmos_sram` switch, Ω·fin (#491's `.op` run,
/// tests/spice/bank_trap_corners_unit.rs `tt()`): the sizing rule's and
/// the on groups' cold start's estimate (the deck runs the BSIM-CMG card).
pub const R_ON_FIN: f64 = 6801.8;

/// One fin's gate capacitance, F [I] (an SRAM 1-fin gate, about a sixth
/// of [`crate::bank_trace::Stage::c_gate`]'s three T-gate pairs): sizes the
/// gate drivers only (the deck runs the BSIM-CMG card).
pub const C_GG_FIN: f64 = 50e-18;

/// The gate drivers' time constant, s: a tenth of the gates' 5 ns edge at
/// the 10 MHz pick, far past ngspice's step there (~12 ps).
pub const TAU_GATE: f64 = 0.5e-9;

/// The trace's classes.
pub fn trace() -> Vec<&'static str> {
    TRACE.lines().filter(|l| !l.is_empty()).collect()
}

/// A group of a complementary pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// On when its bit of the data code is set.
    Data,
    /// On when it is clear.
    Ballast,
}

impl Kind {
    /// Both, in deck order.
    pub const BOTH: [Kind; 2] = [Kind::Data, Kind::Ballast];

    /// Its tag in node names.
    pub fn tag(self) -> char {
        match self {
            Kind::Data => 'd',
            Kind::Ballast => 'q',
        }
    }
}

/// One bit's group (each pair is two of the same).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Group {
    /// The bit.
    pub bit: u32,
    /// Stages.
    pub stages: u32,
    /// Capacitance, F.
    pub c: f64,
    /// The series resistance (the stages' own, `τ / c`), Ω.
    pub r: f64,
    /// The switch's fins.
    pub nfin: u32,
    /// Its gate driver's output resistance, Ω.
    pub r_gate: f64,
}

impl Group {
    /// The switch's estimated on-resistance, Ω.
    pub fn r_on(&self) -> f64 {
        R_ON_FIN / f64::from(self.nfin)
    }
}

/// The fins of a switch feeding `stages` stages of T-gate resistance
/// `r_stage` (Ω) at `r_on_fin` Ω·fin (module notes).
pub fn fins(stages: u32, r_on_fin: f64, r_stage: f64) -> u32 {
    (f64::from(stages) * r_on_fin / r_stage).ceil().max(1.0) as u32
}

/// A FinFET-switched ballast plan (module notes).
#[derive(Debug, Clone, PartialEq)]
pub struct FinBallast {
    /// Stages per step.
    pub step: u32,
    /// Binary groups per kind.
    pub bits: u32,
    /// One step's capacitance, F.
    pub lsb: f64,
    /// The data code of each cycle from cycle 0.
    pub codes: Vec<u64>,
    /// Per bit, its group.
    pub groups: Vec<Group>,
    /// The switches' 1-fin device.
    pub nmos: Device,
    /// The gates' high level, V.
    pub vdd: f64,
    /// #18's enable energy of each cycle of one phase, `½ c_gate V²` per
    /// toggled ballast stage ([`Ballast::plan`]), J.
    pub model_enable: Vec<f64>,
    /// The groups' measured draw, if calibrated (module notes).
    pub cal: Option<BallastCal>,
}

impl FinBallast {
    /// The plan over `cycles` cycles (and one past) of the classes
    /// `steps` with `stage`, switched by `nmos` at `vdd`.
    pub fn new(
        steps: &[&str],
        cycles: usize,
        stage: &Stage,
        (nmos, vdd): (&Device, f64),
    ) -> Result<FinBallast, String> {
        let data = loads(steps, cycles + 1, END, stage)?;
        let p = Ballast::plan(Some(Ballast { step: STEP }), &data, stage, vdd);
        if p.bits == 0 {
            return Err("a trace of one load needs no ballast".into());
        }
        let lsb = f64::from(STEP) * stage.c;
        let top = (1u64 << p.bits) - 1;
        let codes = p
            .loads
            .iter()
            .map(|l| top - (l.1 / lsb).round() as u64)
            .collect();
        let r_stage = stage.tau / stage.c;
        let groups = (0..p.bits)
            .map(|bit| {
                let stages = STEP << bit;
                let c = f64::from(stages) * stage.c;
                let nfin = fins(stages, R_ON_FIN, r_stage);
                Group {
                    bit,
                    stages,
                    c,
                    r: stage.tau / c,
                    nfin,
                    r_gate: TAU_GATE / (f64::from(nfin) * C_GG_FIN),
                }
            })
            .collect();
        Ok(FinBallast {
            step: STEP,
            bits: p.bits,
            lsb,
            codes,
            groups,
            nmos: nmos.clone(),
            vdd,
            model_enable: p.enable,
            cal: None,
        })
    }

    /// The same plan with the calibrated start `cal` (module notes).
    pub fn with_cal(mut self, cal: BallastCal) -> Self {
        self.cal = Some(cal);
        self
    }

    /// The largest code, `2^bits − 1`.
    pub fn top(&self) -> u64 {
        (1u64 << self.bits) - 1
    }

    /// The switched swing `G_p`, F.
    pub fn swing(&self) -> f64 {
        self.top() as f64 * self.lsb
    }

    /// The data code of cycle `c` (−1 repeats 0; past the plan, its last).
    pub fn code(&self, c: i64) -> u64 {
        let i = c.clamp(0, self.codes.len() as i64 - 1) as usize;
        self.codes[i]
    }

    /// Whether the `kind` group of `bit` is on in cycle `c`.
    pub fn on(&self, c: i64, bit: u32, kind: Kind) -> bool {
        let set = self.code(c) >> bit & 1 == 1;
        set == (kind == Kind::Data)
    }

    /// The capacitance of the `kind` groups on in cycle `c`, F.
    pub fn on_c(&self, c: i64, kind: Kind) -> f64 {
        self.groups
            .iter()
            .filter(|g| self.on(c, g.bit, kind))
            .map(|g| g.c)
            .sum()
    }

    /// The pairs whose groups swap from cycle `c − 1` to `c`.
    pub fn toggles(&self, c: i64) -> u32 {
        (self.code(c - 1) ^ self.code(c)).count_ones()
    }

    /// The fins of one phase's switches.
    pub fn fins(&self) -> u32 {
        2 * self.groups.iter().map(|g| g.nfin).sum::<u32>()
    }

    /// `rails` on `d` with each rest less the swing, or with a calibration
    /// less `c_eff` and the drives and even starts moved to the groups'
    /// draw (module notes); an error if a rest is not larger than what it
    /// gives up or the calibration is not whole.
    pub fn rails(&self, d: &Design, rails: &[Banked]) -> Result<Vec<Banked>, String> {
        if let Some(cal) = &self.cal {
            cal.check()?;
        }
        rails.iter().map(|r| self.rail(d, r)).collect()
    }

    /// One rail of [`FinBallast::rails`].
    fn rail(&self, d: &Design, r: &Banked) -> Result<Banked, String> {
        let old = r.split.rest;
        let take = self.cal.as_ref().map_or(self.swing(), |c| c.c_eff);
        let mut x = r.clone();
        x.split.rest.c -= take;
        if !x.split.rest.c.is_finite() || x.split.rest.c <= 0.0 {
            return Err(format!(
                "φ{}: rest {:e} F not above the ballast's {take:e} F",
                r.ph, old.c
            ));
        }
        let Some(cal) = &self.cal else {
            return Ok(x);
        };
        let new = x.split.rest;
        for (k, j) in d.bank.harmonics().zip(&mut x.drive.j) {
            let w = d.w(k);
            *j = *j + (new.y(w) - old.y(w)) * d.target(k) + cal.i[k];
        }
        // Every ballast group is in series with Cbl, so steady-state DC is 0;
        // cal.i[0] is a start-state off-switch leakage transient and is not
        // added to drive.dc.
        if let Some(even) = &mut x.even {
            for (v, k) in even.iter_mut().zip(EVENS) {
                *v = *v + be::voltage(be::rail_y(d, &r.split, old.tau, &[], k), 1, cal.i[k]);
            }
        }
        Ok(x)
    }
}

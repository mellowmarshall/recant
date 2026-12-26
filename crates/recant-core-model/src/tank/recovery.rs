use super::{PICKS, core_hold, cycle_loads, cycle_op_stages, stage_data};
use crate::energy::{Prices, Tables};
use crate::invariants::{Invariant, Violation};
use crate::pipeline::{Core, CycleSnap};
use recant_energy::Base;
use recant_energy::calibrate::{self, TYPICAL};

const PPM: u128 = 1_000_000;

#[doc = "Cumulative UNCALIBRATED [I] data-rail energy in integer attojoules.
At every cycle, input equals closing storage plus total heat plus total returns."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TankBalance {
    #[doc = "Absolute cycle at the end of this prefix."]
    pub cycle: u64,
    #[doc = "Gross energy supplied since the start of observation, including irreversible burns."]
    pub input_aj: u128,
    #[doc = "Energy available for recovery in the next cycle."]
    pub stored_aj: u64,
    #[doc = "Energy returned from previous cycles' charges."]
    pub recovered_aj: u128,
    #[doc = "Total heat, including the full price of every retired BURN."]
    pub dissipated_aj: u128,
    #[doc = "Heat for identical rail loads with the irreversible burn cost removed."]
    pub zero_burn_aj: u128,
    #[doc = "BURN instructions retired since the start of observation."]
    pub burns: u64,
}

#[derive(Clone, Copy, Debug)]
struct Rates {
    stage_f: f64,
    eta_ppm: u128,
    burn_aj: u64,
}

pub(crate) fn reference_prices() -> Result<&'static Prices, String> {
    static PRICES: recant_meter::Once<Result<Prices, String>> = recant_meter::Once::new();
    PRICES
        .get_or_init(|| {
            let (hz, name, _) = calibrate::PICKS[0];
            Prices::at(&Tables::committed()?, hz, TYPICAL, name)
        })
        .as_ref()
        .map_err(Clone::clone)
}

impl Rates {
    fn committed() -> Result<Self, String> {
        let prices = reference_prices()?;
        let eta = *prices.etas().first().ok_or("missing tank efficiency")?;
        let burn = prices
            .params
            .costs
            .iter()
            .find(|c| c.class == "burn" && c.base == Base::Cmos)
            .ok_or("missing CMOS burn price")?;
        let burn_aj = (prices.cmos.0 * burn.k.lo * 1e18).round() as u64;
        if prices.hz != PICKS[0].f || !(0.0..=1.0).contains(&eta) || burn_aj == 0 {
            return Err("invalid tank pick, efficiency or burn price".into());
        }
        Ok(Self {
            stage_f: stage_data()?.c,
            eta_ppm: (eta * PPM as f64).round() as u128,
            burn_aj,
        })
    }
}

#[doc = "Constant-space checker for the peak data rail before ballast (UNCALIBRATED).
Each cycle charges the new load (½ C V²) and discharges the preceding load.
The final charge stays in storage across a direction change. This diagnostic
is separate from the priced core ledger and excludes dummy loads and enable gates.

Uses the tank trace's 10 MHz swing, the first stage-2 η as a recovery fraction
in parts per million [I], and the low CMOS price of a BURN. Stored energy
rounds to the nearest aJ. Returned energy rounds down and heat rounds up."]
#[derive(Clone, Debug)]
pub struct Recovery {
    rates: Rates,
    hold: u64,
    threads: usize,
    balance: TankBalance,
}

impl Recovery {
    #[doc = "Start an empty tank at the core's current cycle, holding all its contexts and latches."]
    pub fn new(core: &Core) -> Result<Self, String> {
        static RATES: recant_meter::Once<Result<Rates, String>> = recant_meter::Once::new();
        if core.timing.threads == 0 {
            return Err("tank observation needs a barrel slot".into());
        }
        Ok(Self {
            rates: RATES.get_or_init(Rates::committed).clone()?,
            hold: core_hold(core),
            threads: core.timing.threads,
            balance: TankBalance {
                cycle: core.cycle,
                ..TankBalance::default()
            },
        })
    }

    #[doc = "Last verified prefix."]
    pub fn balance(&self) -> TankBalance {
        self.balance
    }

    fn charge(&self, snap: &CycleSnap) -> u64 {
        let (_, data_f) = cycle_loads(&cycle_op_stages(snap), self.hold, self.rates.stage_f);
        (0.5 * data_f * PICKS[0].vdd.powi(2) * 1e18).round() as u64
    }

    #[doc = "Check a proposed next prefix against a pipeline observation without committing it."]
    pub fn check_next(&self, snap: &CycleSnap, next: &TankBalance) -> Result<(), Violation> {
        self.verify(snap, self.charge(snap), next)
    }

    fn verify(&self, snap: &CycleSnap, charge: u64, next: &TankBalance) -> Result<(), Violation> {
        let prev = self.balance;
        let fail = |invariant, detail: &str| Violation {
            invariant,
            cycle: snap.cycle,
            thread: (snap.cycle % self.threads as u64) as usize,
            detail: format!("{detail}: {prev:?} -> {next:?}"),
        };
        let opening = u128::from(prev.stored_aj);
        let target = opening * self.rates.eta_ppm;
        let returned = next.recovered_aj.checked_sub(prev.recovered_aj);
        if prev.cycle.checked_add(1) != Some(snap.cycle)
            || next.cycle != snap.cycle
            || !returned.is_some_and(|r| r <= opening && (r * PPM..(r + 1) * PPM).contains(&target))
        {
            return Err(fail(
                Invariant::ChargeRecovery,
                "nonconsecutive cycle or invalid return from opening charge",
            ));
        }
        let burn = u128::from(self.rates.burn_aj);
        if snap.wb_ops > 2
            || snap.wb_burns > snap.wb_ops
            || prev.burns.checked_add(u64::from(snap.wb_burns)) != Some(next.burns)
            || next.zero_burn_aj < prev.zero_burn_aj
            || next.dissipated_aj.checked_sub(next.zero_burn_aj)
                != Some(u128::from(next.burns) * burn)
        {
            return Err(fail(
                Invariant::BurnDissipation,
                "irreversible heat differs from retired burns",
            ));
        }
        if next.stored_aj != charge
            || next.input_aj.checked_sub(prev.input_aj)
                != Some(u128::from(charge) + u128::from(snap.wb_burns) * burn)
            || next
                .input_aj
                .checked_sub(next.recovered_aj)
                .and_then(|e| e.checked_sub(next.dissipated_aj))
                != Some(u128::from(next.stored_aj))
        {
            return Err(fail(
                Invariant::TankConservation,
                "input differs from load or stored plus dissipated plus recovered energy",
            ));
        }
        Ok(())
    }

    #[doc = "Advance one observed cycle, leaving the last good balance intact on failure."]
    pub fn push(&mut self, snap: &CycleSnap) -> Result<(), Violation> {
        let prev = self.balance;
        let stored_aj = self.charge(snap);
        let opening = u128::from(prev.stored_aj);
        let recovered = opening * self.rates.eta_ppm / PPM;
        let loss = (opening * (PPM - self.rates.eta_ppm)).div_ceil(PPM);
        let burn = u128::from(snap.wb_burns) * u128::from(self.rates.burn_aj);
        let next = TankBalance {
            cycle: snap.cycle,
            input_aj: prev.input_aj + u128::from(stored_aj) + burn,
            stored_aj,
            recovered_aj: prev.recovered_aj + recovered,
            dissipated_aj: prev.dissipated_aj + loss + burn,
            zero_burn_aj: prev.zero_burn_aj + loss,
            burns: prev.burns + u64::from(snap.wb_burns),
        };
        self.verify(snap, stored_aj, &next)?;
        self.balance = next;
        Ok(())
    }
}

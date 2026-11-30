//! App 4's power boundary (#54): the CR2032 cell, the ambient harvesters,
//! the per-wake ADC / sensor / IO overhead and the sleep floor of
//! [`crate::apps_battery`]. Every value here is an input [I], the same for
//! Recant and Baseline A; only the compute energy per event differs.
//!
//! **Load.** At an event rate `f`, the load is
//! `f · (compute + wake + n · ADC sample + IO) + sleep`, `n` the event's
//! ADC samples. **Drain.** The cell is primary (not rechargeable): the
//! harvester feeds the load directly, the cell gives only the deficit,
//! and its self-discharge is not offset by the harvester. So the drain is
//! `max(0, load − harvest) + self-discharge`, and the lifetime is the
//! cell's energy over the drain, capped by its shelf life.

/// Seconds in one year (365.25 days).
pub const YEAR_S: f64 = 365.25 * 86_400.0;

/// Seconds in one day.
pub const DAY_S: f64 = 86_400.0;

/// The event rates of every table, Hz [I].
pub const DUTY_HZ: [f64; 4] = [0.1, 1.0, 10.0, 100.0];

/// A primary coin cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Its name and the source of its figures.
    pub name: &'static str,
    /// Nominal capacity, mAh.
    pub capacity_mah: f64,
    /// Nominal voltage, V.
    pub volts: f64,
    /// Self-discharge, the fraction of its energy lost per year.
    pub self_discharge_per_year: f64,
    /// Shelf life, years: the cap of every lifetime.
    pub shelf_years: f64,
}

/// The CR2032 [I]: Panasonic CR2032 datasheet nominal capacity 225 mAh at
/// the nominal 3.0 V; self-discharge about 1 %/year and a shelf life of
/// about 10 years (lithium manganese dioxide coin cells, the datasheet's
/// storage figures).
pub const CR2032: Cell = Cell {
    name: "Panasonic CR2032 (Li/MnO2), datasheet nominal",
    capacity_mah: 225.0,
    volts: 3.0,
    self_discharge_per_year: 0.01,
    shelf_years: 10.0,
};

impl Cell {
    /// Usable energy, J: mAh × 3.6 C/mAh × V.
    pub fn energy_j(&self) -> f64 {
        self.capacity_mah * 3.6 * self.volts
    }

    /// The mean self-discharge power, W.
    pub fn self_discharge_w(&self) -> f64 {
        self.energy_j() * self.self_discharge_per_year / YEAR_S
    }

    /// The shelf life, s.
    pub fn shelf_s(&self) -> f64 {
        self.shelf_years * YEAR_S
    }
}

/// An ambient energy harvester class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Harvester {
    /// Its name.
    pub name: &'static str,
    /// Its conditions [I].
    pub conditions: &'static str,
    /// Mean harvested power into the load after its own conversion, W [I].
    pub watts: f64,
}

/// The harvester classes, weakest first [I].
pub const HARVESTERS: [Harvester; 4] = [
    Harvester {
        name: "none (battery only)",
        conditions: "no harvester",
        watts: 0.0,
    },
    Harvester {
        name: "indoor photovoltaic",
        conditions: "about 1 cm² amorphous-Si cell at about 200 lux office light (class 10..50 µW)",
        watts: 20e-6,
    },
    Harvester {
        name: "wearable TEG",
        conditions: "body-heat thermoelectric generator, ΔT about 1..2 K (class about 30 µW)",
        watts: 30e-6,
    },
    Harvester {
        name: "piezo vibration",
        conditions: "cantilever at machine-vibration resonance, about 0.1 g (class 20..100 µW)",
        watts: 50e-6,
    },
];

/// The per-wake overhead outside compute and the sleep floor, charged the
/// same to Recant and Baseline A [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wake {
    /// One wake from deep sleep (regulator and oscillator start), J [I].
    pub wake_j: f64,
    /// One ADC sample with its reference and the sensor driver, J [I].
    pub adc_sample_j: f64,
    /// One sensor bus transaction (configure and read), J [I].
    pub io_j: f64,
    /// The sleep floor (RTC and SRAM retention), W [I].
    pub sleep_w: f64,
}

/// The overhead of every table [I]: wake 3.0 V × 1 mA × 50 µs = 150 nJ;
/// a 12-bit SAR ADC sample with its reference and driver 3 mW × 1 µs =
/// 3 nJ; one SPI / I²C sensor transaction 3.0 V × 0.5 mA × 40 µs = 60 nJ;
/// sleep 150 nA at 3.0 V = 0.45 µW.
pub const WAKE: Wake = Wake {
    wake_j: 150e-9,
    adc_sample_j: 3e-9,
    io_j: 60e-9,
    sleep_w: 0.45e-6,
};

/// Where an arm stands at one rate and harvester.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The harvester covers the whole load: only self-discharge drains
    /// the cell.
    SelfPowered,
    /// The cell gives the deficit.
    BatteryLimited,
    /// One event's active time is longer than the event period.
    Infeasible,
}

impl Status {
    /// Its name in the report.
    pub fn name(self) -> &'static str {
        match self {
            Status::SelfPowered => "SELF-POWERED",
            Status::BatteryLimited => "BATTERY-LIMITED",
            Status::Infeasible => "INFEASIBLE",
        }
    }
}

/// The system around the compute: a cell and the wake overhead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    /// The cell.
    pub cell: Cell,
    /// The wake overhead and the sleep floor.
    pub wake: Wake,
}

/// The system of every table: the [`CR2032`] and [`WAKE`].
pub const SYSTEM: System = System {
    cell: CR2032,
    wake: WAKE,
};

impl System {
    /// The overhead of one event of `adc_samples` samples, J.
    pub fn overhead_j(&self, adc_samples: u32) -> f64 {
        let w = &self.wake;
        w.wake_j + f64::from(adc_samples) * w.adc_sample_j + w.io_j
    }

    /// One whole event, J: compute plus the overhead.
    pub fn event_j(&self, compute_j: f64, adc_samples: u32) -> f64 {
        compute_j + self.overhead_j(adc_samples)
    }

    /// The mean load at `hz`, W (module docs).
    pub fn load_w(&self, compute_j: f64, adc_samples: u32, hz: f64) -> f64 {
        hz * self.event_j(compute_j, adc_samples) + self.wake.sleep_w
    }

    /// The cell's mean drain at load `load_w` and harvest `harvest_w`, W.
    pub fn drain_w(&self, load_w: f64, harvest_w: f64) -> f64 {
        (load_w - harvest_w).max(0.0) + self.cell.self_discharge_w()
    }

    /// The lifetime at load `load_w` and harvest `harvest_w`, s.
    pub fn lifetime_s(&self, load_w: f64, harvest_w: f64) -> f64 {
        (self.cell.energy_j() / self.drain_w(load_w, harvest_w)).min(self.cell.shelf_s())
    }

    /// The highest energy-neutral event rate at harvest `harvest_w`, Hz:
    /// where the load equals the harvest (0 when the harvest is under the
    /// sleep floor).
    pub fn neutral_hz(&self, compute_j: f64, adc_samples: u32, harvest_w: f64) -> f64 {
        (harvest_w - self.wake.sleep_w).max(0.0) / self.event_j(compute_j, adc_samples)
    }

    /// The status of an arm whose event is `compute_j` over `active_s`, at
    /// `hz` and harvest `harvest_w`.
    pub fn status(
        &self,
        compute_j: f64,
        active_s: f64,
        adc_samples: u32,
        hz: f64,
        harvest_w: f64,
    ) -> Status {
        if hz * active_s > 1.0 {
            Status::Infeasible
        } else if self.load_w(compute_j, adc_samples, hz) <= harvest_w {
            Status::SelfPowered
        } else {
            Status::BatteryLimited
        }
    }

    /// The system ratio at `hz`: Recant's load over Baseline A's, from
    /// their compute per event `recant_j` and `baseline_j`.
    pub fn ratio(&self, recant_j: f64, baseline_j: f64, adc_samples: u32, hz: f64) -> f64 {
        self.load_w(recant_j, adc_samples, hz) / self.load_w(baseline_j, adc_samples, hz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cr2032_is_2430_j_and_0_770_uw_of_self_discharge() {
        assert_eq!(CR2032.energy_j(), 2430.0);
        let uw = CR2032.self_discharge_w() * 1e6;
        assert!((uw - 0.770).abs() < 5e-4, "{uw}");
        assert!(HARVESTERS.windows(2).all(|w| w[0].watts < w[1].watts));
    }
}

use crate::{Result, circuit::Circuit};

#[derive(Default, Debug, Clone)]
pub struct Ledger {
    pub core: f64,
    pub battery: f64,
    pub channel: [f64; 3],
    pub weak: f64,
    pub reverse: f64,
    pub junction: f64,
    pub mos_work: f64,
    pub cap_work: f64,
    pub tree: f64,
    pub pilot: f64,
    pub coil: f64,
    pub storage: f64,
    pub supplied: f64,
    pub recovered: f64,
}

impl Ledger {
    pub fn conduction(&self) -> f64 {
        self.channel.iter().sum()
    }

    pub fn recovery(&self) -> f64 {
        100. * self.recovered / self.supplied
    }

    pub fn network(&self) -> f64 {
        100. * (self.battery - self.core - self.tree - self.pilot - self.coil - self.storage)
            / self.battery
    }

    pub fn tellegen(&self) -> f64 {
        100. * (self.core - self.conduction() - self.mos_work - self.cap_work - self.junction)
            / self.core
    }

    pub fn validate(&self) -> Result<()> {
        if !(self.core > 0.
            && self.battery > 0.
            && self.conduction() > 0.
            && self.channel.iter().all(|&loss| loss >= 0.)
            && self.junction >= 0.
            && self.weak >= 0.
            && self.reverse >= 0.
            && self.recovery().is_finite()
            && self.tellegen().abs() <= 0.01
            && self.network().abs() <= 1.)
        {
            return Err(format!(
                "power balance failed: core {} J, Tellegen {}%, network {}%",
                self.core,
                self.tellegen(),
                self.network()
            ));
        }
        Ok(())
    }

    pub fn port(&mut self, work: f64) {
        self.core += work;
        self.supplied += work.max(0.);
        self.recovered += (-work).max(0.);
    }

    pub fn network_step(&mut self, c: &Circuit, v: &[f64], dc: f64, dt: f64) {
        self.core += dc;
        self.battery += dc;
        for k in 0..4 {
            let p = v[4 + k];
            let s = v[12 + k];
            let i = (p - s) / c.r[k];
            self.port(s * i * dt);
            self.tree += i * i * c.r[k] * dt;
            if let Some(t) = &c.tank {
                let x = p - c.vdd / 2.;
                let y = v[8 + k];
                let gm = t.loss + t.gain * (1. - (x * x + y * y) / t.amp.powi(2));
                let cmd = (gm * x + t.lock * (v[8 + (k + 3) % 4] - x)) / t.z;
                self.battery += c.vdd * (cmd.max(0.) - 0.5 * y / t.z) * dt;
                self.pilot += (c.vdd * cmd.max(0.) - p * cmd) * dt;
                self.coil += t.loss * y * y / t.z * dt;
            } else {
                self.battery += p * i * dt;
            }
        }
    }
}

pub fn stored(c: &Circuit, v: &[f64]) -> f64 {
    c.tank.as_ref().map_or(0., |t| {
        (0..4)
            .map(|k| 0.5 * (t.c * v[4 + k].powi(2) + t.l * (v[8 + k] / t.z).powi(2)))
            .sum()
    })
}

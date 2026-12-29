use crate::{Result, circuit::Circuit};
use std::fmt::Write;

pub const CLAMP: usize = 8;

impl Circuit {
    pub fn amplitudes(&self) -> (f64, f64, f64) {
        let r = self.third;
        let peak = if r > 1. / 9. {
            let x = ((1. + 3. * r) / (12. * r)).sqrt();
            x * (1. + 3. * r - 4. * r * x * x)
        } else {
            1. - r
        };
        let a = (self.vdd - self.low) / (2. * peak);
        ((self.vdd + self.low) / 2., a, a * r)
    }

    pub fn drive(&self, text: &mut String, k: usize) {
        let (dc, a1, a3) = self.amplitudes();
        let phase = -90 * k as i32;
        let hz = self.hz;
        if self.third == 0. {
            writeln!(text, "Vp{k} p{k} 0 sin({dc} {a1} {hz} 0 0 {phase})").unwrap();
        } else {
            writeln!(text, "Vp{k} p{k} h{k} sin({dc} {a1} {hz} 0 0 {phase})").unwrap();
            writeln!(
                text,
                "Vh{k} h{k} 0 sin(0 {a3} {} 0 0 {})",
                3. * hz,
                3 * phase
            )
            .unwrap();
        }
    }

    pub fn shape(&mut self, low: f64, third: f64, shifted: bool) -> Result<()> {
        if self.tank.is_some()
            || !(-0.25..=0.).contains(&low)
            || third.abs() > 0.25
            || !third.is_finite()
        {
            return Err("invalid driven clock".into());
        }
        self.low = low;
        self.third = third;
        self.shifted = shifted;
        for k in 0..4 {
            self.initial[4 + k] = self.clock(k, 0.);
            self.initial[12 + k] = self.initial[4 + k];
        }
        let rail = if shifted { "vclamp" } else { "y0" };
        self.ids.remove(&self.names[CLAMP]);
        self.names[CLAMP] = rail.into();
        self.ids.insert(rail.into(), CLAMP);
        self.initial[CLAMP] = if shifted { low } else { 0. };
        for m in &mut self.mos {
            let [g, d, s] = m.nodes;
            if g != 2 && m.body == s && matches!(s, 0 | CLAMP) {
                m.body = if shifted { CLAMP } else { 0 };
                m.nodes[2] = m.body;
            }
            if g == 2 {
                self.initial[d] = self.initial[s];
            }
        }
        Ok(())
    }
}

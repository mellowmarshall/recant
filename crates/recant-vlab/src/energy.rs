use crate::{
    Result,
    raw::{Sample, Trace},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(crate) struct Window<'a> {
    pub trace: &'a Trace,
    pub a: f64,
    pub b: f64,
    first: Sample,
    last: Sample,
    lo: usize,
    hi: usize,
}

impl<'a> Window<'a> {
    pub fn new(trace: &'a Trace, a: f64, b: f64) -> Result<Self> {
        if !(trace.t[0] <= a && a < b && b <= trace.end()) {
            return Err("invalid measurement window".into());
        }
        Ok(Self {
            trace,
            a,
            b,
            first: trace.at(a),
            last: trace.at(b),
            lo: trace.t.partition_point(|x| *x < a),
            hi: trace.t.partition_point(|x| *x < b),
        })
    }

    pub fn work(self, x: impl Fn(usize) -> f64, y: impl Fn(usize) -> f64) -> f64 {
        let mut sum = 0.;
        let (mut t, mut v, mut i) = (self.a, self.first.eval(&x), self.first.eval(&y));
        for (k, &next) in self.trace.t.iter().enumerate().take(self.hi).skip(self.lo) {
            let (u, j) = (x(k), y(k));
            sum += 0.25 * (v + u) * (i + j) * (next - t);
            (t, v, i) = (next, u, j);
        }
        sum + 0.25 * (self.last.eval(&x) + v) * (self.last.eval(&y) + i) * (self.b - t)
    }

    fn delta(self, scale: f64, f: impl Fn(usize) -> f64) -> f64 {
        let a = self.first.eval(&f);
        let b = self.last.eval(&f);
        0.5 * scale * (b - a) * (b + a)
    }
}

type Terms = BTreeMap<&'static str, f64>;

#[derive(Default, Serialize)]
pub(crate) struct Book {
    source: Terms,
    loss: Terms,
    ports: Terms,
    stored: Terms,
}

#[derive(Serialize)]
pub(crate) struct Energy {
    #[serde(rename = "supplied_J")]
    pub supplied: f64,
    #[serde(rename = "loss_J")]
    pub loss: f64,
    #[serde(rename = "ports_J")]
    pub ports: f64,
    #[serde(rename = "stored_J")]
    pub stored: f64,
    #[serde(rename = "dissipated_J")]
    pub dissipated: f64,
    #[serde(rename = "tank_delta_J")]
    pub tank: Option<f64>,
    pub residual_pct: f64,
    pub residual_bat_pct: f64,
    #[serde(flatten)]
    terms: Book,
}

#[doc = "Require both independent absolute energy residuals to be at most 0.1 percent."]
pub fn closes(total_pct: f64, battery_pct: f64) -> bool {
    [total_pct, battery_pct]
        .into_iter()
        .all(|v| (0.0..=0.1).contains(&v))
}

impl Energy {
    pub fn closed(&self) -> bool {
        closes(self.residual_pct, self.residual_bat_pct)
    }
}

impl Book {
    fn finish(self) -> Result<Energy> {
        let supplied: f64 = self.source.values().sum();
        let loss: f64 = self.loss.values().sum();
        let ports: f64 = self.ports.values().sum();
        let stored: f64 = self.stored.values().sum();
        let dissipated = loss + ports;
        let tank = self
            .stored
            .get("coil_field")
            .map(|v| v + self.stored.get("board_trim").copied().unwrap_or(0.));
        let battery = *self.source.get("battery").ok_or("missing battery")?;
        let error = 100. * (supplied - (dissipated + stored)).abs();
        let residual_pct = error / supplied.abs().max(1e-30);
        let residual_bat_pct = error / battery.abs().max(1e-30);
        if ![error, residual_pct, residual_bat_pct]
            .iter()
            .all(|v| v.is_finite())
            || tank.is_some_and(|x| !x.is_finite())
        {
            return Err("non-finite ledger".into());
        }
        Ok(Energy {
            supplied,
            loss,
            ports,
            stored,
            dissipated,
            tank,
            residual_pct,
            residual_bat_pct,
            terms: self,
        })
    }
}

pub(crate) struct Meter<'a> {
    pub w: Window<'a>,
    book: Book,
}

impl<'a> Meter<'a> {
    pub fn new(w: Window<'a>) -> Self {
        Self {
            w,
            book: Book::default(),
        }
    }
    pub fn finish(self) -> Result<Energy> {
        self.book.finish()
    }

    fn power(&self, p: &str, m: &str, name: &str) -> Result<f64> {
        let tr = self.w.trace;
        let (v, u, i) = (tr.wave(p)?, tr.wave(m)?, tr.wave(&format!("i(v{name})"))?);
        Ok(self.w.work(|k| v[k] - u[k], |k| i[k]))
    }
    pub fn source(&mut self, name: &str, p: &str, m: &str, group: &'static str) -> Result<()> {
        *self.book.source.entry(group).or_default() -= self.power(p, m, name)?;
        Ok(())
    }
    pub fn driver(&mut self, name: &str) -> Result<()> {
        *self.book.source.entry("generator").or_default() += self.power(name, "pgnd", name)?;
        Ok(())
    }
    pub fn port(&mut self, name: &str, p: &str, group: &'static str) -> Result<()> {
        *self.book.ports.entry(group).or_default() += self.power(p, "0", name)?;
        Ok(())
    }
    pub fn nonlinear(&mut self, name: &str, p: &str, m: &str, group: &'static str) -> Result<()> {
        *self.book.loss.entry(group).or_default() += self.power(p, m, name)?;
        Ok(())
    }
    pub fn r(&mut self, p: &str, m: &str, r: f64, group: &'static str) -> Result<()> {
        if !r.is_finite() || r <= 0. {
            return Err("invalid resistance".into());
        }
        let (v, u) = (self.w.trace.wave(p)?, self.w.trace.wave(m)?);
        let drop = |k: usize| v[k] - u[k];
        *self.book.loss.entry(group).or_default() += self.w.work(drop, |k| drop(k) / r);
        Ok(())
    }
    pub fn c(&mut self, p: &str, m: &str, c: f64, group: &'static str) -> Result<()> {
        if !c.is_finite() || c < 0. {
            return Err("invalid capacitance".into());
        }
        let (v, u) = (self.w.trace.wave(p)?, self.w.trace.wave(m)?);
        *self.book.stored.entry(group).or_default() += self.w.delta(c, |k| v[k] - u[k]);
        Ok(())
    }
    pub fn l(&mut self, name: &str, l: f64, group: &'static str) -> Result<()> {
        if !l.is_finite() || l <= 0. {
            return Err("invalid inductance".into());
        }
        let i = self.w.trace.wave(&format!("i(l{name})"))?;
        *self.book.stored.entry(group).or_default() += self.w.delta(l, |k| i[k]);
        Ok(())
    }
    pub fn mutual(&mut self, a: &str, b: &str, m: f64, group: &'static str) -> Result<()> {
        let i = self.w.trace.wave(&format!("i(l{a})"))?;
        let j = self.w.trace.wave(&format!("i(l{b})"))?;
        let product = |s: Sample| s.get(i) * s.get(j);
        *self.book.stored.entry(group).or_default() +=
            m * (product(self.w.last) - product(self.w.first));
        Ok(())
    }
}

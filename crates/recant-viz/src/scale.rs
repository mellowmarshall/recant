//! Axis scales: linear with 1-2-5 ticks, and base-10 logarithmic with
//! decade ticks. A tick is its position in user units and its label.

/// A tick: position (user units) and label.
pub type Tick = (f64, String);

/// The 1-2-5 step nearest `span / target` from above; 1 for a span that
/// is not finite and positive.
pub fn nice_step(span: f64, target: usize) -> f64 {
    if !(span.is_finite() && span > 0.0) {
        return 1.0;
    }
    let raw = span / target.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let n = match f {
        f if f <= 1.0 => 1.0,
        f if f <= 2.0 => 2.0,
        f if f <= 5.0 => 5.0,
        _ => 10.0,
    };
    n * mag
}

/// A linear map from the domain `d0..d1` to the range `r0..r1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Linear {
    /// Domain start.
    pub d0: f64,
    /// Domain end.
    pub d1: f64,
    /// Range start (user units).
    pub r0: f64,
    /// Range end (user units).
    pub r1: f64,
}

impl Linear {
    /// The domain `0..max` rounded up to a 1-2-5 step (`1` when `max` is
    /// not positive), over `r0..r1`.
    pub fn zero_to(max: f64, r0: f64, r1: f64) -> Linear {
        let top = match max > 0.0 && max.is_finite() {
            true => {
                let s = nice_step(max, 5);
                (max / s).ceil() * s
            }
            false => 1.0,
        };
        Linear {
            d0: 0.0,
            d1: top,
            r0,
            r1,
        }
    }

    /// The position of `v`; the range start for a value or domain span
    /// that is not finite, or an empty domain.
    pub fn at(&self, v: f64) -> f64 {
        let span = self.d1 - self.d0;
        match v.is_finite() && span.is_finite() && span != 0.0 {
            true => self.r0 + (v - self.d0) / span * (self.r1 - self.r0),
            false => self.r0,
        }
    }

    /// About `target` ticks on 1-2-5 steps inside the domain, labelled
    /// with the step's decimals; none for a domain that is not finite and
    /// increasing.
    pub fn ticks(&self, target: usize) -> Vec<Tick> {
        let span = self.d1 - self.d0;
        if !(self.d0.is_finite() && span.is_finite() && span > 0.0) {
            return Vec::new();
        }
        let step = nice_step(self.d1 - self.d0, target);
        let dec = match step >= 1.0 {
            true => 0,
            false => (-step.log10().floor()) as usize,
        };
        let first = (self.d0 / step - 1e-9).ceil() as i64;
        let last = (self.d1 / step + 1e-9).floor() as i64;
        (first..=last)
            .map(|k| {
                let v = k as f64 * step;
                (self.at(v), format!("{v:.dec$}"))
            })
            .collect()
    }
}

/// A base-10 logarithmic map from whole decades `10^e0..10^e1` to the
/// range `r0..r1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Log10 {
    /// First decade's exponent.
    pub e0: i32,
    /// Last decade's exponent.
    pub e1: i32,
    /// Range start (user units).
    pub r0: f64,
    /// Range end (user units).
    pub r1: f64,
}

impl Log10 {
    /// The whole decades around `lo..hi`, over `r0..r1`; `1..10` for
    /// bounds that are not finite and positive.
    pub fn around(lo: f64, hi: f64, r0: f64, r1: f64) -> Log10 {
        let good = |v: f64| v.is_finite() && v > 0.0;
        let (lo, hi) = match good(lo) && good(hi) {
            true => (lo, hi.max(lo)),
            false => (1.0, 10.0),
        };
        let e0 = lo.log10().floor() as i32;
        let e1 = (hi.log10().ceil() as i32).max(e0 + 1);
        Log10 { e0, e1, r0, r1 }
    }

    /// The position of `v`; the range start for a value that is not
    /// finite and positive.
    pub fn at(&self, v: f64) -> f64 {
        if !(v.is_finite() && v > 0.0) {
            return self.r0;
        }
        let decades = (self.e1 - self.e0).max(1) as f64;
        let t = (v.log10() - self.e0 as f64) / decades;
        self.r0 + t * (self.r1 - self.r0)
    }

    /// One tick per decade, labelled in plain decimals (`0.1`, `1`, `10`).
    pub fn ticks(&self) -> Vec<Tick> {
        (self.e0..=self.e1)
            .map(|e| (self.at(10f64.powi(e)), decade(e)))
            .collect()
    }
}

/// `10^e` in plain decimals.
///
/// ```
/// use recant_viz::scale::decade;
/// assert_eq!((decade(-2), decade(0), decade(3)), ("0.01".into(), "1".into(), "1000".into()));
/// ```
pub fn decade(e: i32) -> String {
    match e >= 0 {
        true => format!("1{}", "0".repeat(e as usize)),
        false => format!("0.{}1", "0".repeat((-e - 1) as usize)),
    }
}

//! Axis scales: linear with 1-2-5 ticks, and base-10 logarithmic with
//! decade ticks. A tick is its position in user units and its label.

const MAX_PLAIN_DECADE: u32 = 350;

/// A tick: position (user units) and label.
pub type Tick = (f64, String);

/// The 1-2-5 step nearest `span / target` from above; 1 for a span that
/// is not finite and positive.
pub fn nice_step(span: f64, target: usize) -> f64 {
    if !(span.is_finite() && span > 0.0) {
        return 1.0;
    }
    let raw = span / target.max(1) as f64;
    if !(raw.is_finite() && raw > 0.0) {
        return span;
    }
    let mag = 10f64.powf(raw.log10().floor());
    if !(mag.is_finite() && mag > 0.0) {
        return span;
    }
    let f = raw / mag;
    let n = match f {
        f if f <= 1.0 => 1.0,
        f if f <= 2.0 => 2.0,
        f if f <= 5.0 => 5.0,
        _ => 10.0,
    };
    let step = n * mag;
    if step.is_finite() && step > 0.0 {
        step
    } else {
        span
    }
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
                let rounded = (max / s).ceil() * s;
                if rounded.is_finite() && rounded > 0.0 {
                    rounded
                } else {
                    max
                }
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
        if !(self.d0.is_finite() && self.d1.is_finite() && span.is_finite() && span > 0.0) {
            return Vec::new();
        }
        let step = nice_step(span, target);
        let lo = self.d0 / step;
        let hi = self.d1 / step;
        if !(lo.is_finite() && hi.is_finite() && lo.abs() <= 1e15 && hi.abs() <= 1e15) {
            return Vec::new();
        }
        let dec = match step >= 1.0 {
            true => 0,
            false => (-step.log10().floor()).clamp(0.0, 325.0) as usize,
        };
        let first = (lo - 1e-9).ceil() as i64;
        let last = (hi + 1e-9).floor() as i64;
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
        let decades = (i64::from(self.e1) - i64::from(self.e0)).max(1) as f64;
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
    let mag = e.unsigned_abs();
    if mag > MAX_PLAIN_DECADE {
        return format!("1e{e}");
    }
    match e >= 0 {
        true => format!("1{}", "0".repeat(mag as usize)),
        false => format!("0.{}1", "0".repeat((mag - 1) as usize)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Linear, Log10, decade, nice_step};

    #[test]
    fn extreme_nice_step_and_linear_scales_do_not_panic_or_nan() {
        let tiny = nice_step(1e-320, 10_000);
        assert!(tiny.is_finite() && tiny > 0.0);
        let sub = nice_step(f64::from_bits(1), 1);
        assert!(sub.is_finite() && sub > 0.0);
        let huge = nice_step(f64::MAX, 1);
        assert!(huge.is_finite() && huge > 0.0);

        let zero_tiny = Linear::zero_to(1e-320, 0.0, 100.0);
        assert!(zero_tiny.d1.is_finite() && zero_tiny.d1 > 0.0);
        let ticks = zero_tiny.ticks(10_000);
        assert!(ticks.iter().all(|(x, _)| x.is_finite()));

        let offset = Linear {
            d0: 1e20,
            d1: 1e20 + 1e5,
            r0: 0.0,
            r1: 100.0,
        };
        assert!(offset.ticks(5).is_empty());
    }

    #[test]
    fn extreme_log10_and_decade_do_not_overflow_or_oom() {
        let log = Log10 {
            e0: i32::MIN,
            e1: i32::MAX,
            r0: 0.0,
            r1: 100.0,
        };
        assert!(log.at(10.0).is_finite());
        assert_eq!(decade(i32::MIN), format!("1e{}", i32::MIN));
        assert_eq!(decade(i32::MAX), format!("1e{}", i32::MAX));
        assert_eq!(decade(-1), "0.1");
        assert_eq!(decade(0), "1");
    }
}

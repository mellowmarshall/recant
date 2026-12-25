//! Rectangles on layers, pin labels, and the spacing model the router uses
//! to keep its own shapes apart.
//!
//! The model is conservative against the DRM's edge-length classes
//! (M1.S.1–6, M2.S.1–6, V0.S.1–3, V1.S.1–3, LIG.S.4): two shapes facing
//! each other (their projections overlap on one axis) need the long-edge
//! spacing only when both facing edges are longer than the threshold, the
//! tip-to-side spacing when one is, and the tip-to-tip spacing otherwise
//! (the DRM's 27 nm middle class is taken at the tip-to-tip value); shapes
//! that only meet at corners need the corner spacing. Touching or
//! overlapping shapes are one polygon and are not checked against each
//! other. The real check is the DRC deck ([`crate::klayout`]).

use crate::rules::{Layer, Rules};

/// An axis-aligned rectangle `[x0, x1) × [y0, y1)` in database units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left.
    pub x0: i64,
    /// Bottom.
    pub y0: i64,
    /// Right.
    pub x1: i64,
    /// Top.
    pub y1: i64,
}

impl Rect {
    /// The rectangle from its corners (any order).
    pub fn new(xa: i64, ya: i64, xb: i64, yb: i64) -> Rect {
        Rect {
            x0: xa.min(xb),
            y0: ya.min(yb),
            x1: xa.max(xb),
            y1: ya.max(yb),
        }
    }

    /// The square of side `w` centred on `(x, y)` (`w` even in database
    /// units).
    pub fn square(x: i64, y: i64, w: i64) -> Rect {
        Rect::new(x - w / 2, y - w / 2, x + w / 2, y + w / 2)
    }

    /// Width.
    pub fn w(&self) -> i64 {
        self.x1 - self.x0
    }

    /// Height.
    pub fn h(&self) -> i64 {
        self.y1 - self.y0
    }

    /// Whether the two touch or overlap (one polygon when on one layer).
    pub fn touches(&self, o: &Rect) -> bool {
        self.x0 <= o.x1 && o.x0 <= self.x1 && self.y0 <= o.y1 && o.y0 <= self.y1
    }

    /// The gaps along x and y (0 where the projections overlap).
    fn gaps(&self, o: &Rect) -> (i64, i64) {
        let gx = (o.x0 - self.x1).max(self.x0 - o.x1).max(0);
        let gy = (o.y0 - self.y1).max(self.y0 - o.y1).max(0);
        (gx, gy)
    }
}

/// The spacing classes of one layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spacing {
    /// Both facing edges longer than `long`.
    pub space: i64,
    /// One facing edge longer than `long`.
    pub tip_side: i64,
    /// Neither facing edge longer than `long`.
    pub tip: i64,
    /// Corner to corner.
    pub corner: i64,
    /// The long-edge threshold.
    pub long: i64,
}

impl Spacing {
    /// M1.
    pub fn m1(r: &Rules) -> Spacing {
        Spacing {
            space: r.m1_space,
            tip_side: r.m1_tip_side,
            tip: r.m1_tip_space,
            corner: r.m1_corner,
            long: r.m1_long,
        }
    }

    /// M2.
    pub fn m2(r: &Rules) -> Spacing {
        Spacing {
            space: r.m2_space,
            tip_side: r.m2_tip_side,
            tip: r.m2_tip_space,
            corner: r.m2_corner,
            long: r.m2_long,
        }
    }

    /// M3.
    pub fn m3(r: &Rules) -> Spacing {
        Spacing {
            space: r.m3_space,
            tip_side: r.m3_tip_side,
            tip: r.m3_tip_space,
            corner: r.m3_corner,
            long: r.m3_long,
        }
    }

    /// LIG: its shapes here are short (one gate contact each), so every
    /// pair keeps the tip-to-tip spacing in every direction.
    pub fn lig(r: &Rules) -> Spacing {
        let s = r.lig_tip_space;
        Spacing {
            space: s,
            tip_side: s,
            tip: s,
            corner: s,
            long: i64::MAX,
        }
    }

    /// A via layer: the aligned spacing when facing, else the corner one.
    pub fn via(space: i64, corner: i64) -> Spacing {
        Spacing {
            space,
            tip_side: space,
            tip: space,
            corner,
            long: 0,
        }
    }

    /// Whether `a` and `b` (on this layer) are too close.
    pub fn clash(&self, a: &Rect, b: &Rect) -> bool {
        if a.touches(b) {
            return false;
        }
        let (gx, gy) = a.gaps(b);
        let need = |la: i64, lb: i64| match (la > self.long, lb > self.long) {
            (true, true) => self.space,
            (true, false) | (false, true) => self.tip_side,
            (false, false) => self.tip,
        };
        if gy == 0 {
            // side by side: facing vertical edges
            gx < need(a.h(), b.h())
        } else if gx == 0 {
            gy < need(a.w(), b.w())
        } else {
            gx * gx + gy * gy < self.corner * self.corner
        }
    }

    pub(crate) fn max_reach(&self) -> i64 {
        self.space
            .max(self.tip_side)
            .max(self.tip)
            .max(self.corner.abs())
            .max(0)
    }
}

/// A text label (a pin name) on a pin layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// Layer.
    pub layer: Layer,
    /// Position.
    pub x: i64,
    /// Position.
    pub y: i64,
    /// Text.
    pub text: String,
}

/// A cell layout: rectangles by layer, labels, and its boundary.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    /// Cell name.
    pub name: String,
    /// Rectangles.
    pub rects: Vec<(Layer, Rect)>,
    /// Pin labels.
    pub labels: Vec<Label>,
    /// Width, database units.
    pub width: i64,
    /// Height, database units.
    pub height: i64,
}

impl Layout {
    /// The rectangles on `layer`.
    pub fn on(&self, layer: Layer) -> impl Iterator<Item = &Rect> {
        self.rects
            .iter()
            .filter(move |(l, _)| *l == layer)
            .map(|(_, r)| r)
    }

    /// The pairs of rectangles on `layer` closer than `sp` allows (touching
    /// pairs are one polygon and are not checked): the router's spacing
    /// model run over the drawn cell. The ORFS deck does not check M1
    /// spacing between short edges (its M1 space checks drop every marker
    /// that touches an edge of 36 nm or less), so this is the check that
    /// can fail on the generator's M1.
    pub fn clashes(&self, layer: Layer, sp: &Spacing) -> Vec<(Rect, Rect)> {
        let on: Vec<&Rect> = self.on(layer).collect();
        let mut out = Vec::new();
        for (i, a) in on.iter().enumerate() {
            for b in &on[i + 1..] {
                if sp.clash(a, b) {
                    out.push((**a, **b));
                }
            }
        }
        out
    }

    /// `n` copies abutted left to right, one cell width apart (a placed
    /// row, flat, for the abutment check), with the first copy's labels.
    pub fn row(&self, n: usize) -> Layout {
        let mut out = Layout {
            name: format!("{}_x{n}", self.name),
            labels: self.labels.clone(),
            width: n as i64 * self.width,
            height: self.height,
            ..Layout::default()
        };
        for k in 0..n as i64 {
            let dx = k * self.width;
            out.rects.extend(
                self.rects
                    .iter()
                    .map(|(l, r)| (*l, Rect::new(r.x0 + dx, r.y0, r.x1 + dx, r.y1))),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_classes() {
        let r = Rules::asap7();
        let m1 = Spacing::m1(&r);
        let d = |nm: f64| r.du(nm);
        // two long parallel strips 18 nm apart pass, 17 nm fail
        let a = Rect::new(0, 0, d(18.0), d(100.0));
        let b = |gap: f64| Rect::new(d(18.0 + gap), 0, d(36.0 + gap), d(100.0));
        assert!(!m1.clash(&a, &b(18.0)) && m1.clash(&a, &b(17.0)));
        // two short pads need 31 nm end to end
        let p = Rect::new(0, 0, d(18.0), d(28.0));
        let q = |gap: f64| Rect::new(0, d(28.0 + gap), d(18.0), d(56.0 + gap));
        assert!(m1.clash(&p, &q(30.0)) && !m1.clash(&p, &q(31.0)));
        // corners: 20 nm
        let c = |g: f64| Rect::new(d(18.0 + g), d(28.0 + g), d(36.0 + g), d(56.0 + g));
        assert!(m1.clash(&p, &c(14.0)) && !m1.clash(&p, &c(15.0)));
        assert!(!m1.clash(&p, &Rect::new(d(18.0), 0, d(30.0), d(10.0))));
    }
}

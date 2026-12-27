use super::{Invalid, Result, require};
use crate::rules::{Layer, Rules};
use crate::spatial_links::{
    KeepoutBox, RoutedGeometry, RoutedSpatialLink, SpatialLinkRules, router::offset_polyline,
};

pub(super) type Point = (i32, i32);
pub(super) type Bounds = (Point, Point);
type Um = (f64, f64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Mask {
    pub name: &'static str,
    pub layer: Layer,
}

impl Mask {
    pub fn def(self) -> String {
        format!("T{}_{}", self.layer.1, self.name)
    }
}

pub(super) struct Trace {
    pub mask: Mask,
    pub width: i32,
    pub points: Vec<Point>,
    bends: Option<Vec<Point>>,
}

impl Trace {
    pub fn drawn(&self) -> &[Point] {
        self.bends.as_deref().unwrap_or(&self.points)
    }
}

#[derive(Default)]
pub(super) struct Routing {
    pub traces: Vec<Trace>,
    pub cuts: Vec<(Mask, Bounds)>,
    pub rings: Vec<Trace>,
    pub keepouts: Vec<(Mask, Bounds)>,
}

pub(super) struct Grid {
    pub rules: Rules,
    pub size: Point,
}

impl Grid {
    pub fn new(r: &SpatialLinkRules) -> Result<Self> {
        let rules = Rules::asap7();
        let size = (
            units(&rules, r.die_width_um)?,
            units(&rules, r.die_height_um)?,
        );
        require(size.0 > 0 && size.1 > 0, "empty die")?;
        Ok(Self { rules, size })
    }

    pub fn mask(&self, name: &'static str, tier: u8) -> Mask {
        let l = &self.rules.layers;
        let number = match name {
            "DIE" => l.boundary.0,
            "M4" => l.m4.0,
            "V4" => l.v4.0,
            "M5" => l.m5.0,
            "V5" => 55,
            "M6" => 60,
            "ISLAND" => 120,
            "KEEP" => 121,
            "RDL" => 122,
            "TSV" => 123,
            "CU" => 124,
            "SERDES" => 125,
            "WDM" => 126,
            "RING" => 127,
            "PIN" => 128,
            _ => unreachable!("internal mask"),
        };
        Mask {
            name,
            layer: Layer(number, tier.into()),
        }
    }

    pub fn point(&self, (x, y): Um) -> Result<Point> {
        let p = (units(&self.rules, x)?, units(&self.rules, y)?);
        require(
            p.0 <= self.size.0 && p.1 <= self.size.1,
            "point outside die",
        )?;
        Ok(p)
    }

    pub fn rect(&self, lo: Um, hi: Um) -> Result<Bounds> {
        let (a, b) = (self.point(lo)?, self.point(hi)?);
        require(a.0 < b.0 && a.1 < b.1, "degenerate rectangle")?;
        Ok((a, b))
    }

    fn square(&self, (x, y): Um, radius: f64) -> Result<Bounds> {
        self.rect((x - radius, y - radius), (x + radius, y + radius))
    }

    pub fn keepout(&self, tier: u8, b: KeepoutBox) -> Result<(Mask, Bounds)> {
        Ok((
            self.mask("KEEP", tier),
            self.rect((b.x0_um, b.y0_um), (b.x1_um, b.y1_um))?,
        ))
    }

    fn trace(&self, mask: Mask, width: f64, path: &[Um]) -> Result<Trace> {
        let width = units(&self.rules, width)?;
        require(
            width > 0 && (2..=8191).contains(&path.len()),
            "invalid GDS path size",
        )?;
        let points = path
            .iter()
            .map(|&p| self.point(p))
            .collect::<Result<Vec<_>>>()?;
        let margin = width / 2 + width % 2;
        for &(x, y) in &points {
            require(
                x >= margin
                    && y >= margin
                    && x <= self.size.0 - margin
                    && y <= self.size.1 - margin,
                "path footprint outside die",
            )?;
        }
        require(
            points.windows(2).all(|p| p[0] != p[1]),
            "collapsed path segment",
        )?;
        Ok(Trace {
            mask,
            width,
            points,
            bends: None,
        })
    }

    pub fn routing(&self, link: &RoutedSpatialLink, r: &SpatialLinkRules) -> Result<Routing> {
        let mut out = Routing::default();
        let tier = link.spec.src.tier;
        match &link.geometry {
            RoutedGeometry::SyncWire(g) => {
                let pitch = g.wire_width_um + r.wire_min_spacing_um;
                for i in 0..link.spec.lanes {
                    let shift = (i as f64 - (link.spec.lanes - 1) as f64 / 2.) * pitch;
                    let lane = offset_polyline(&g.points_um, shift);
                    require(lane.len() == g.points_um.len(), "wire lane collapsed")?;
                    for (pair, s) in lane.windows(2).zip(&g.segments) {
                        require(
                            (pair[1].0 - pair[0].0) * (s.end_um.0 - s.start_um.0)
                                + (pair[1].1 - pair[0].1) * (s.end_um.1 - s.start_um.1)
                                > 0.0,
                            "wire lane inverted",
                        )?;
                        out.traces.push(self.trace(
                            self.mask(s.layer, tier),
                            g.wire_width_um,
                            pair,
                        )?);
                    }
                    for p in lane {
                        out.cuts
                            .push((self.mask("V5", tier), self.square(p, g.wire_width_um / 2.)?));
                    }
                }
            }
            RoutedGeometry::HybridBond(g) => {
                if !g.rdl_points_um.is_empty() {
                    out.traces.push(self.trace(
                        self.mask("RDL", tier),
                        r.wire_width_um,
                        &g.rdl_points_um,
                    )?);
                }
                for t in g.tier_low..=g.tier_high {
                    out.keepouts.push(self.keepout(t, g.koz_bbox_um)?);
                    for &p in &g.bump_centers_um {
                        out.cuts
                            .push((self.mask("TSV", t), self.square(p, g.tsv_diameter_um / 2.)?));
                        out.cuts.push((
                            self.mask("CU", t),
                            self.square(p, (g.tsv_diameter_um + g.bump_pitch_um) / 4.)?,
                        ));
                    }
                }
            }
            RoutedGeometry::SerDes(g) => {
                for lane in &g.lanes_geom {
                    for points in [&lane.p_points_um, &lane.n_points_um] {
                        out.traces.push(self.trace(
                            self.mask("SERDES", tier),
                            r.wire_width_um,
                            points,
                        )?);
                    }
                }
            }
            RoutedGeometry::OpticalWdm(g) => {
                let width = 0.5;
                let mask = self.mask("WDM", tier);
                let pts = &g.points_um;
                let mut guide = self.trace(mask, width, pts)?;
                let rounded = rounded_guide(pts, g.bend_radius_um);
                guide.bends = Some(self.trace(mask, width, &rounded)?.points);
                out.traces.push(guide);
                let last = pts.len() - 1;
                for (end, next) in [(pts[0], pts[1]), (pts[last], pts[last - 1])] {
                    out.keepouts
                        .push((self.mask("KEEP", tier), self.square(end, g.mrr_keepout_um)?));
                    let radius = g.mrr_keepout_um / 3.;
                    let gap = 0.2;
                    let spacing = radius + width + gap;
                    let (x, y) = if end.0 == next.0 {
                        (end.0 + spacing, end.1)
                    } else {
                        (end.0, end.1 + spacing)
                    };
                    let ring = (0..=64)
                        .map(|i| {
                            let angle = std::f64::consts::TAU * f64::from(i % 64) / 64.;
                            (x + radius * angle.cos(), y + radius * angle.sin())
                        })
                        .collect::<Vec<_>>();
                    out.rings
                        .push(self.trace(self.mask("RING", tier), width, &ring)?);
                }
            }
        }
        Ok(out)
    }
}

fn units(rules: &Rules, v: f64) -> Result<i32> {
    let db = (v / rules.dbu.um()).round();
    if !v.is_finite() || v < 0. || db > f64::from(i32::MAX) {
        return Err(Invalid(format!("invalid or overflowing coordinate {v}")));
    }
    Ok(db as i32)
}

fn rounded_guide(points: &[Um], radius: f64) -> Vec<Um> {
    let mut guide = vec![points[0]];
    for corner in points.windows(3) {
        let (x, y) = corner[1];
        let tangent = |(u, v): Um| {
            (
                (u - x).clamp(-radius, radius),
                (v - y).clamp(-radius, radius),
            )
        };
        let a = tangent(corner[0]);
        let b = tangent(corner[2]);
        for i in 0..=16 {
            let (sin, cos) = (std::f64::consts::FRAC_PI_2 * f64::from(i) / 16.).sin_cos();
            let p = (
                x + a.0 * (1. - sin) + b.0 * (1. - cos),
                y + a.1 * (1. - sin) + b.1 * (1. - cos),
            );
            if guide
                .last()
                .is_none_or(|prev| (prev.0 - p.0).hypot(prev.1 - p.1) > 1e-9)
            {
                guide.push(p);
            }
        }
    }
    guide.push(points[points.len() - 1]);
    guide
}

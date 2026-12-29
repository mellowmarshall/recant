#![doc = "Exact 2D convex-hull perimeter (Andrew's monotone chain) and ETG/HPWL/1D geometric wire-capacity primitives."]

use super::{EtgError, Result};

#[doc = "A 2D Euclidean coordinate in micrometres."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point2D {
    #[doc = "Horizontal coordinate in micrometres."]
    pub x_um: f64,
    #[doc = "Vertical coordinate in micrometres."]
    pub y_um: f64,
}

impl Point2D {
    #[doc = "Construct a 2D point."]
    pub const fn new(x_um: f64, y_um: f64) -> Self {
        Self { x_um, y_um }
    }

    #[doc = "Euclidean distance between two points in micrometres."]
    pub fn dist(self, other: Self) -> f64 {
        (self.x_um - other.x_um).hypot(self.y_um - other.y_um)
    }
}

fn cross(o: Point2D, a: Point2D, b: Point2D) -> f64 {
    (a.x_um - o.x_um) * (b.y_um - o.y_um) - (a.y_um - o.y_um) * (b.x_um - o.x_um)
}

#[doc = "Exact 2D convex hull via Andrew's monotone chain in O(k log k) time."]
pub fn convex_hull(points: &[Point2D]) -> Result<Vec<Point2D>> {
    for p in points {
        if !p.x_um.is_finite() || !p.y_um.is_finite() {
            return Err(EtgError::NonFinite);
        }
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x_um.total_cmp(&b.x_um).then(a.y_um.total_cmp(&b.y_um)));
    let mut pts: Vec<Point2D> = Vec::with_capacity(sorted.len());
    for p in sorted {
        if let Some(last) = pts.last()
            && (p.x_um - last.x_um).abs() <= 1e-9
            && (p.y_um - last.y_um).abs() <= 1e-9
        {
            continue;
        }
        pts.push(p);
    }
    if pts.len() <= 2 {
        return Ok(pts);
    }
    let mut lower: Vec<Point2D> = Vec::with_capacity(pts.len());
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-12
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Point2D> = Vec::with_capacity(pts.len());
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-12
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    Ok(lower)
}

#[doc = "Closed Euclidean perimeter of the 2D convex hull in micrometres (2*d for 2 distinct sites)."]
pub fn hull_perimeter(points: &[Point2D]) -> Result<f64> {
    let hull = convex_hull(points)?;
    let perim = match hull.len() {
        0 | 1 => 0.0,
        2 => 2.0 * hull[0].dist(hull[1]),
        n => {
            let mut sum = 0.0;
            for i in 0..n {
                sum += hull[i].dist(hull[(i + 1) % n]);
            }
            sum
        }
    };
    if !perim.is_finite() {
        return Err(EtgError::NonFinite);
    }
    Ok(perim)
}

#[doc = "Euclidean Tensor Geometry wire-capacity lower bound: 0.5 * Perim(ConvHull) * log2(d)."]
pub fn etg_wire_capacity_bit_um(points: &[Point2D], bit_width: u16) -> Result<f64> {
    if bit_width == 0 {
        return Err(EtgError::Invalid("bit_width"));
    }
    let val = 0.5 * hull_perimeter(points)? * f64::from(bit_width);
    if !val.is_finite() {
        return Err(EtgError::NonFinite);
    }
    Ok(val)
}

#[doc = "Classical half-perimeter wirelength (HPWL) scaled by bit width."]
pub fn hpwl_bit_um(points: &[Point2D], bit_width: u16) -> Result<f64> {
    if bit_width == 0 {
        return Err(EtgError::Invalid("bit_width"));
    }
    for p in points {
        if !p.x_um.is_finite() || !p.y_um.is_finite() {
            return Err(EtgError::NonFinite);
        }
    }
    if points.len() <= 1 {
        return Ok(0.0);
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        min_x = min_x.min(p.x_um);
        max_x = max_x.max(p.x_um);
        min_y = min_y.min(p.y_um);
        max_y = max_y.max(p.y_um);
    }
    let val = ((max_x - min_x) + (max_y - min_y)) * f64::from(bit_width);
    if !val.is_finite() {
        return Err(EtgError::NonFinite);
    }
    Ok(val)
}

#[doc = "Single-axis 1D projection span max(dx, dy) * bit_width representing a 2-way cut lower bound."]
pub fn single_axis_span_bit_um(points: &[Point2D], bit_width: u16) -> Result<f64> {
    if bit_width == 0 {
        return Err(EtgError::Invalid("bit_width"));
    }
    for p in points {
        if !p.x_um.is_finite() || !p.y_um.is_finite() {
            return Err(EtgError::NonFinite);
        }
    }
    if points.len() <= 1 {
        return Ok(0.0);
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        min_x = min_x.min(p.x_um);
        max_x = max_x.max(p.x_um);
        min_y = min_y.min(p.y_um);
        max_y = max_y.max(p.y_um);
    }
    let val = (max_x - min_x).max(max_y - min_y) * f64::from(bit_width);
    if !val.is_finite() {
        return Err(EtgError::NonFinite);
    }
    Ok(val)
}

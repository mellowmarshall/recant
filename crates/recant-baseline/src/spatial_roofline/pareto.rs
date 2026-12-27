use super::model::Curve;
use super::{Bottleneck, MAX_POINTS, Point, RooflineError, count, positive};
use crate::spatial_crossover::Anchor;

#[doc = "Always maximize throughput and minimize EDP. Area is optional."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objectives {
    #[doc = "Two objectives."]
    ThroughputEdp,
    #[doc = "Also minimize occupied silicon."]
    ThroughputEdpArea,
}

#[doc = "Indices of nondominated points in decreasing throughput order.
For equal objectives retain one representative, preferring lower area,
then canonical fabric and lower requested clock. The ordering ensures
that a later point cannot dominate an earlier one."]
pub fn extract_pareto(
    points: &[Point],
    objectives: Objectives,
) -> Result<Vec<usize>, RooflineError> {
    count(points.len(), MAX_POINTS, "points")?;
    for p in points {
        positive(p.throughput_gops, "throughput")?;
        positive(p.edp_js, "EDP")?;
        positive(p.area_mm2, "area")?;
        positive(p.frequency_hz, "frequency Hz")?;
    }
    let mut order: Vec<_> = (0..points.len()).collect();
    order.sort_by(|&i, &j| {
        let (p, q) = (&points[i], &points[j]);
        q.throughput_gops
            .total_cmp(&p.throughput_gops)
            .then(p.edp_js.total_cmp(&q.edp_js))
            .then(p.area_mm2.total_cmp(&q.area_mm2))
            .then(p.fabric.cmp(&q.fabric))
            .then(p.frequency_hz.total_cmp(&q.frequency_hz))
    });
    let mut frontier: Vec<usize> = Vec::new();
    for i in order {
        let p = &points[i];
        if !frontier.iter().any(|&j| {
            let q = &points[j];
            q.edp_js <= p.edp_js
                && (objectives == Objectives::ThroughputEdp || q.area_mm2 <= p.area_mm2)
        }) {
            frontier.push(i);
        }
    }
    Ok(frontier)
}

#[doc = "CMOS divided by spatial. Knees are positive, attainable sustained
frequencies at this intensity, independent of the sampled clock grid.
None means there is no such equality before bandwidth or TDP saturation."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    #[doc = "Energy ratio."]
    pub energy_ratio: f64,
    #[doc = "Energy-delay product ratio."]
    pub edp_ratio: f64,
    #[doc = "Energy equality on the leakage side, Hz."]
    pub energy_low_hz: Option<f64>,
    #[doc = "Energy equality on the ramp side, Hz."]
    pub energy_high_hz: Option<f64>,
    #[doc = "EDP equality, Hz."]
    pub edp_knee_hz: Option<f64>,
}

#[doc = "Log derivatives within the selected regime at fixed operation count.
At ties use the reported bottleneck's branch."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensitivity {
    #[doc = "d ln(EDP) / d ln(operational intensity)."]
    pub edp_oi: f64,
    #[doc = "d ln(throughput) / d ln(TDP)."]
    pub throughput_tdp: f64,
}

impl Curve {
    #[doc = "With K resident operations/cycle, E = a f + b + c/f.
    Energy roots have product c/a. EDP equality gives
    (K EDP_cmos - a) f² - b f - c = 0."]
    pub(super) fn compare(
        &self,
        anchor: Anchor,
        energy_j: f64,
        edp_js: f64,
    ) -> Result<Comparison, RooflineError> {
        let cmos_j = positive(anchor.pj_per_instruction * 1e-12, "CMOS energy")?;
        let cmos_js = positive(cmos_j * anchor.cpi / (anchor.clock_mhz * 1e6), "CMOS EDP")?;
        let b = self.fixed_j + self.link_j;
        let c = positive(self.leakage_w / self.ipc, "leakage coefficient")?;
        let limit = self.link_hz.min(self.thermal_hz);
        let attainable = |f| positive(f, "CMOS knee").map(|hz| (hz <= limit).then_some(hz));
        let half = (cmos_j - b) / 2.0;
        let threshold = self.slope.sqrt() * c.sqrt();
        let (energy_low_hz, energy_high_hz) = if half < threshold {
            (None, None)
        } else {
            let numerator = half + (half - threshold).sqrt() * (half + threshold).sqrt();
            (
                attainable(c / numerator)?,
                attainable(numerator / self.slope)?,
            )
        };
        let margin = self.ipc * cmos_js - self.slope;
        let edp_knee_hz = if margin > 0.0 {
            let half_b = b / 2.0;
            attainable((half_b + half_b.hypot(margin.sqrt() * c.sqrt())) / margin)?
        } else {
            None
        };
        Ok(Comparison {
            energy_ratio: positive(cmos_j / energy_j, "energy ratio")?,
            edp_ratio: positive(cmos_js / edp_js, "EDP ratio")?,
            energy_low_hz,
            energy_high_hz,
            edp_knee_hz,
        })
    }

    #[doc = "Differentiate P = P_static + K f (a f + b) implicitly on the
    thermal branch. Only link energy in b varies inversely with OI."]
    pub(super) fn sensitivity(
        &self,
        hz: f64,
        energy_j: f64,
        active: Bottleneck,
    ) -> Result<Sensitivity, RooflineError> {
        let ramp = self.slope * hz;
        let leak = self.leakage_w / (self.ipc * hz);
        let gradient = positive(2.0 * ramp + self.fixed_j + self.link_j, "power slope")?;
        let (clock_oi, throughput_tdp) = match active {
            Bottleneck::LinkBandwidth => (1.0, 0.0),
            Bottleneck::ThermalTdp => (self.link_j / gradient, energy_j / gradient),
            Bottleneck::Compute | Bottleneck::FifoArea => (0.0, 0.0),
        };
        let edp_oi = ((ramp - leak) * clock_oi - self.link_j) / energy_j - clock_oi;
        if !edp_oi.is_finite() || !throughput_tdp.is_finite() {
            return Err(RooflineError::NonFinite("elasticity"));
        }
        Ok(Sensitivity {
            edp_oi,
            throughput_tdp,
        })
    }
}

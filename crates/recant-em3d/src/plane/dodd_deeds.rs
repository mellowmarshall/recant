use crate::{Loop, MU0, Result, plane::Loading, positive, sigma, strip::Z};
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    f64::consts::{PI, TAU},
};

const U_MAX: f64 = 24.0;
const U_OSC_CAP: f64 = 12.0;
const MAX_INIT_SUB: usize = 512;
const MAX_PANELS: usize = 4096;
const TARGET_REL_TOL: f64 = 1e-9;
const ACCEPT_REL_TOL: f64 = 1e-7;

const XGK: [f64; 8] = [
    0.991_455_371_120_812_6,
    0.949_107_912_342_758_5,
    0.864_864_423_359_769_1,
    0.741_531_185_599_394_5,
    0.586_087_235_467_691_1,
    0.405_845_151_377_397_2,
    0.207_784_955_007_898_5,
    0.0,
];

const WGK: [f64; 8] = [
    0.022_935_322_010_529_224,
    0.063_092_092_629_978_56,
    0.104_790_010_322_250_18,
    0.140_653_259_715_525_92,
    0.169_004_726_639_267_9,
    0.190_350_578_064_785_42,
    0.204_432_940_075_298_9,
    0.209_482_141_084_727_82,
];

const WG: [f64; 4] = [
    0.129_484_966_168_869_7,
    0.279_705_391_489_276_64,
    0.381_830_050_505_118_9,
    0.417_959_183_673_469_4,
];

pub(crate) fn bessel_j1(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    if x < 0.0 {
        return -bessel_j1(-x);
    }
    if x == 0.0 {
        return 0.0;
    }
    if x <= 4.0 {
        let half = 0.5 * x;
        let neg_sq = -half * half;
        let mut term = half;
        let mut sum = term;
        for k in 1..20 {
            term *= neg_sq / (k * (k + 1)) as f64;
            sum += term;
            if term.abs() <= 1e-17 * sum.abs() {
                break;
            }
        }
        return sum;
    }
    if x <= 25.0 {
        let mut n = (x.ceil() as usize) + 36;
        if !n.is_multiple_of(2) {
            n += 1;
        }
        let mut jp1 = 0.0;
        let mut j = 1e-300;
        let mut norm = 0.0;
        let mut j1 = 0.0;
        let two_over_x = 2.0 / x;
        for k in (1..=n).rev() {
            let jm1 = (k as f64 * two_over_x) * j - jp1;
            if k == 1 {
                j1 = j;
            }
            if k.is_multiple_of(2) {
                norm += 2.0 * j;
            }
            jp1 = j;
            j = jm1;
            if j.abs() > 1e150 {
                j *= 1e-150;
                jp1 *= 1e-150;
                norm *= 1e-150;
                j1 *= 1e-150;
            }
        }
        norm += j;
        return j1 / norm;
    }
    let inv8x = 1.0 / (8.0 * x);
    let mut p = 1.0;
    let mut q = 0.0;
    let mut term = 1.0;
    for k in 1..=9 {
        let m1 = 2 * k - 1;
        let f1 = (2 * m1 - 1) as f64;
        term *= (4.0 - f1 * f1) / m1 as f64 * inv8x;
        q += if (k - 1) % 2 == 0 { term } else { -term };
        let m2 = 2 * k;
        let f2 = (2 * m2 - 1) as f64;
        term *= (4.0 - f2 * f2) / m2 as f64 * inv8x;
        p += if k % 2 == 0 { term } else { -term };
    }
    let (s, c) = x.sin_cos();
    (p * (s - c) + q * (s + c)) / (PI * x).sqrt()
}

pub(crate) fn slab_reflection(lambda: f64, s: f64, thickness: f64) -> (f64, f64) {
    let lam2 = lambda * lambda;
    let hyp = lam2.hypot(s);
    let alpha = (0.5 * (hyp + lam2)).sqrt();
    let beta = s / (2.0 * alpha);
    let u = lambda / alpha;
    let v = beta / alpha;
    let wm = (v * v) / (1.0 + u);
    let x = 2.0 * alpha * thickness;
    let y = 2.0 * beta * thickness;
    let ex = (-x).exp();
    let sin_half = (0.5 * y).sin();
    let dr = -(-x).exp_m1() + 2.0 * ex * sin_half * sin_half;
    let (sy, cy) = y.sin_cos();
    let di = ex * sy;
    let nr = -v * di;
    let ni = v * dr;
    let (den_r, den_i) = if x >= 1.0 {
        let up = 1.0 + u;
        let er = ex * cy;
        let ei = -di;
        (
            up * u - wm * (-u * er - v * ei),
            up * v - wm * (v * er - u * ei),
        )
    } else {
        (
            2.0 * u + wm * (-u * dr - v * di),
            2.0 * u * v + wm * (v * dr - u * di),
        )
    };
    let mag = den_r * den_r + den_i * den_i;
    (
        (nr * den_r + ni * den_i) / mag,
        (ni * den_r - nr * den_i) / mag,
    )
}

#[derive(Clone, Copy)]
struct Panel {
    lo: f64,
    hi: f64,
    re: f64,
    re_err: f64,
    im: f64,
    im_err: f64,
    score: f64,
    id: usize,
}

impl PartialEq for Panel {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Panel {}

impl PartialOrd for Panel {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Panel {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.id.cmp(&self.id))
    }
}

struct Integrand<'a> {
    rings: &'a [Loop],
    currents: &'a [Z],
    height_m: f64,
    thickness_m: f64,
    s: f64,
    prefactor: f64,
}

impl Integrand<'_> {
    fn eval(&self, u: f64) -> (f64, f64) {
        if !positive(u) {
            return (0.0, 0.0);
        }
        let lambda = u / self.height_m;
        let mut sr = 0.0;
        let mut si = 0.0;
        for (&ring, &cur) in self.rings.iter().zip(self.currents) {
            let decay = if ring.z == 0.0 {
                1.0
            } else {
                (-lambda * ring.z).exp()
            };
            let w = ring.radius * bessel_j1(lambda * ring.radius) * decay;
            sr += cur.re * w;
            si += cur.im * w;
        }
        let spec = self.prefactor * (-2.0 * u).exp() * (sr * sr + si * si);
        let (pr, pi) = slab_reflection(lambda, self.s, self.thickness_m);
        (spec * pr, spec * pi)
    }

    fn gk15(&self, lo: f64, hi: f64) -> (f64, f64, f64, f64) {
        let mid = 0.5 * (lo + hi);
        let half = 0.5 * (hi - lo);
        let (cr, ci) = self.eval(mid);
        let mut kr = WGK[7] * cr;
        let mut ki = WGK[7] * ci;
        let mut gr = WG[3] * cr;
        let mut gi = WG[3] * ci;
        for i in 0..7 {
            let dx = half * XGK[i];
            let (lr, li) = self.eval(mid - dx);
            let (rr, ri) = self.eval(mid + dx);
            let sr = lr + rr;
            let si = li + ri;
            kr += WGK[i] * sr;
            ki += WGK[i] * si;
            if i % 2 == 1 {
                let w = WG[i / 2];
                gr += w * sr;
                gi += w * si;
            }
        }
        kr *= half;
        ki *= half;
        gr *= half;
        gi *= half;
        (kr, (kr - gr).abs(), ki, (ki - gi).abs())
    }
}

fn build_edges(
    a_min: f64,
    a_max: f64,
    height_m: f64,
    thickness_m: f64,
    s: f64,
    max_panels: usize,
) -> Vec<f64> {
    let mut pts = vec![0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 14.0, U_MAX];
    for scale in [
        height_m / a_max,
        height_m / a_min,
        height_m * s.sqrt(),
        0.5 * height_m * s * thickness_m,
    ] {
        for mult in [0.25, 1.0, 4.0] {
            let v = scale * mult;
            if v.is_finite() && v > 1e-12 && v < U_MAX {
                pts.push(v);
            }
        }
    }
    pts.sort_by(f64::total_cmp);
    let mut dedup = Vec::with_capacity(pts.len());
    dedup.push(pts[0]);
    for p in pts.into_iter().skip(1) {
        let last = *dedup.last().unwrap();
        if p - last > 1e-12 * p.max(1.0) {
            dedup.push(p);
        }
    }
    let max_w = TAU * height_m / a_max;
    let mut edges = Vec::with_capacity(dedup.len() + 64);
    edges.push(dedup[0]);
    for b in dedup.into_iter().skip(1) {
        let a = *edges.last().unwrap();
        let remaining_budget = (max_panels / 2).saturating_sub(edges.len());
        if a < U_OSC_CAP && b - a > max_w && remaining_budget > 1 {
            let wanted = ((b - a) / max_w).ceil() as usize;
            let n_sub = wanted.clamp(2, MAX_INIT_SUB.min(remaining_budget));
            for k in 1..=n_sub {
                edges.push(a + (b - a) * (k as f64 / n_sub as f64));
            }
        } else {
            edges.push(b);
        }
    }
    edges
}

pub(crate) fn loading(
    rings: &[Loop],
    currents: &[Z],
    height_m: f64,
    thickness_m: f64,
    f: f64,
    temp: f64,
) -> Result<Loading> {
    loading_with_budget(rings, currents, height_m, thickness_m, f, temp, MAX_PANELS)
}

pub(crate) fn loading_with_budget(
    rings: &[Loop],
    currents: &[Z],
    height_m: f64,
    thickness_m: f64,
    f: f64,
    temp: f64,
    max_panels: usize,
) -> Result<Loading> {
    if rings.is_empty()
        || rings.len() != currents.len()
        || !positive(height_m)
        || !positive(thickness_m)
        || !positive(f)
        || !(-100.0..=200.0).contains(&temp)
    {
        return Err("invalid Dodd-Deeds plane operating point");
    }
    let cond = sigma(temp);
    if !positive(cond) {
        return Err("invalid copper conductivity");
    }
    let mut a_min = f64::INFINITY;
    let mut a_max = 0.0_f64;
    for (&ring, &cur) in rings.iter().zip(currents) {
        if !positive(ring.radius)
            || !ring.z.is_finite()
            || ring.z < 0.0
            || !cur.re.is_finite()
            || !cur.im.is_finite()
        {
            return Err("invalid filament geometry or current");
        }
        a_min = a_min.min(ring.radius);
        a_max = a_max.max(ring.radius);
    }
    let omega = TAU * f;
    let s = omega * MU0 * cond;
    if !positive(s) {
        return Err("invalid Dodd-Deeds skin parameter");
    }
    let integrand = Integrand {
        rings,
        currents,
        height_m,
        thickness_m,
        s,
        prefactor: MU0 * PI / height_m,
    };
    let edges = build_edges(a_min, a_max, height_m, thickness_m, s, max_panels);
    let mut raw = Vec::with_capacity(edges.len().saturating_sub(1));
    let mut re_sum = 0.0;
    let mut im_sum = 0.0;
    for win in edges.windows(2) {
        let (re, re_err, im, im_err) = integrand.gk15(win[0], win[1]);
        if ![re, re_err, im, im_err].into_iter().all(f64::is_finite) {
            return Err("non-finite Dodd-Deeds quadrature sample");
        }
        re_sum += re;
        im_sum += im;
        raw.push((win[0], win[1], re, re_err, im, im_err));
    }
    if !positive(re_sum) || !positive(im_sum) {
        return Err("invalid image or plane loss");
    }
    let re_scale = re_sum;
    let im_scale = im_sum;
    let mut heap = BinaryHeap::with_capacity(raw.len().min(max_panels));
    let mut re_err_sum = 0.0;
    let mut im_err_sum = 0.0;
    let mut next_id = 0usize;
    for (lo, hi, re, re_err, im, im_err) in raw {
        re_err_sum += re_err;
        im_err_sum += im_err;
        heap.push(Panel {
            lo,
            hi,
            re,
            re_err,
            im,
            im_err,
            score: re_err / re_scale + im_err / im_scale,
            id: next_id,
        });
        next_id += 1;
    }
    while heap.len() < max_panels {
        if re_err_sum <= TARGET_REL_TOL * re_sum && im_err_sum <= TARGET_REL_TOL * im_sum {
            re_sum = heap.iter().map(|p| p.re).sum();
            im_sum = heap.iter().map(|p| p.im).sum();
            re_err_sum = heap.iter().map(|p| p.re_err).sum();
            im_err_sum = heap.iter().map(|p| p.im_err).sum();
            if re_err_sum <= TARGET_REL_TOL * re_sum && im_err_sum <= TARGET_REL_TOL * im_sum {
                break;
            }
        }
        let Some(top) = heap.pop() else {
            break;
        };
        let mid = 0.5 * (top.lo + top.hi);
        if !(mid > top.lo && mid < top.hi) {
            heap.push(top);
            break;
        }
        let (lr, lre, li, lie) = integrand.gk15(top.lo, mid);
        let (rr, rre, ri, rie) = integrand.gk15(mid, top.hi);
        if ![lr, lre, li, lie, rr, rre, ri, rie]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err("non-finite Dodd-Deeds quadrature refinement");
        }
        re_sum += (lr + rr) - top.re;
        im_sum += (li + ri) - top.im;
        re_err_sum = (re_err_sum + (lre + rre) - top.re_err).max(0.0);
        im_err_sum = (im_err_sum + (lie + rie) - top.im_err).max(0.0);
        let left_id = next_id;
        let right_id = next_id + 1;
        next_id += 2;
        heap.push(Panel {
            lo: top.lo,
            hi: mid,
            re: lr,
            re_err: lre,
            im: li,
            im_err: lie,
            score: lre / re_scale + lie / im_scale,
            id: left_id,
        });
        heap.push(Panel {
            lo: mid,
            hi: top.hi,
            re: rr,
            re_err: rre,
            im: ri,
            im_err: rie,
            score: rre / re_scale + rie / im_scale,
            id: right_id,
        });
    }
    let final_re: f64 = heap.iter().map(|p| p.re).sum();
    let final_im: f64 = heap.iter().map(|p| p.im).sum();
    let final_re_err: f64 = heap.iter().map(|p| p.re_err).sum();
    let final_im_err: f64 = heap.iter().map(|p| p.im_err).sum();
    let loss_ohm = omega * final_im;
    if !positive(final_re)
        || !positive(loss_ohm)
        || final_re_err > ACCEPT_REL_TOL * final_re
        || final_im_err > ACCEPT_REL_TOL * final_im
    {
        return Err("plane Dodd-Deeds quadrature did not converge");
    }
    Ok(Loading {
        image_h: final_re,
        loss_ohm,
    })
}

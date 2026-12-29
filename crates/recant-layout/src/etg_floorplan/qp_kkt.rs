#![doc = "Strongly-polynomial KKT projection and exact convex trim-QP primitives plus discrete 5-bit and WIN-S12 8-bit MIM quantization."]

use super::{WIN_S12_MIM_INL_LSB, WIN_S12_MIM_LSB_FF, WIN_S12_MIM_Q};

pub(super) const TRIM_REG: f64 = 1e-4;

#[doc = "Discrete binary-weighted MIM capacitor trim bank specification."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MimTrimBank {
    #[doc = "Human-readable bank tag."]
    pub label: &'static str,
    #[doc = "Resolution in bits (5 for coarse 32-level bank, 8 for real-PEX WIN-S12 bank)."]
    pub bits: u8,
    #[doc = "Unit capacitance step per LSB in fF."]
    pub lsb_ff: f64,
    #[doc = "Worst-case integral nonlinearity in LSBs."]
    pub inl_lsb: f64,
    #[doc = "Measured MIM capacitor quality factor Q."]
    pub q_mim: f64,
}

impl MimTrimBank {
    #[doc = "Coarse 5-bit MIM trim bank (32 levels, 0..=31) spanning the target headroom."]
    pub fn five_bit(span_ff: f64) -> Self {
        let lsb_ff = (span_ff / 31.0).max(1.0);
        Self {
            label: "mim_trim_5b",
            bits: 5,
            lsb_ff,
            inl_lsb: 0.35,
            q_mim: 400.0,
        }
    }

    #[doc = "Real-PEX GF180 8-bit non-clipping MIM trim bank (WIN-S12: 0.10007 pF LSB, Q >= 496.5, 0.230 LSB INL)."]
    pub const fn win_s12_8bit() -> Self {
        Self {
            label: "win_s12_mim_trim_8b",
            bits: 8,
            lsb_ff: WIN_S12_MIM_LSB_FF,
            inl_lsb: WIN_S12_MIM_INL_LSB,
            q_mim: WIN_S12_MIM_Q,
        }
    }

    #[doc = "Maximum integer trim code (2^bits - 1)."]
    pub const fn max_code(self) -> u16 {
        ((1_u32 << self.bits) - 1) as u16
    }

    #[doc = "Full-scale capacitance span in fF."]
    pub fn max_cap_ff(self) -> f64 {
        f64::from(self.max_code()) * self.lsb_ff
    }
}

#[doc = "Exact O(4 log 4) Euclidean projection onto the 4D probability simplex."]
pub fn project_simplex_4(v: [f64; 4]) -> [f64; 4] {
    let mut u = v;
    u.sort_by(|a, b| b.total_cmp(a));
    let mut cssv = 0.0;
    let mut rho = 0_usize;
    for (i, &val) in u.iter().enumerate() {
        cssv += val;
        if val - (cssv - 1.0) / (i + 1) as f64 > 0.0 {
            rho = i;
        }
    }
    let theta = (u[..=rho].iter().sum::<f64>() - 1.0) / (rho + 1) as f64;
    [
        (v[0] - theta).max(0.0),
        (v[1] - theta).max(0.0),
        (v[2] - theta).max(0.0),
        (v[3] - theta).max(0.0),
    ]
}

#[doc = "Exact strongly-polynomial O(K log K) projection onto box [0, u_max]^4 with sum(u) <= budget."]
pub fn project_bounded_budget_4(v: [f64; 4], u_max: f64, budget: f64) -> [f64; 4] {
    let u_cap = u_max.max(0.0);
    let b_cap = budget.max(0.0).min(4.0 * u_cap);
    let clipped = [
        v[0].clamp(0.0, u_cap),
        v[1].clamp(0.0, u_cap),
        v[2].clamp(0.0, u_cap),
        v[3].clamp(0.0, u_cap),
    ];
    if clipped.iter().sum::<f64>() <= b_cap + 1e-13 {
        return clipped;
    }
    let mut knots = [
        v[0],
        v[1],
        v[2],
        v[3],
        v[0] - u_cap,
        v[1] - u_cap,
        v[2] - u_cap,
        v[3] - u_cap,
    ];
    knots.sort_by(f64::total_cmp);
    let eval = |mu: f64| -> f64 { v.iter().map(|&y| (y - mu).clamp(0.0, u_cap)).sum() };
    let mut mu_star = knots[knots.len() - 1];
    for pair in knots.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (sa, sb) = (eval(a), eval(b));
        if sa + 1e-13 >= b_cap && sb - 1e-13 <= b_cap {
            mu_star = if (sa - sb).abs() > 1e-15 {
                a + (sa - b_cap) * (b - a) / (sa - sb)
            } else {
                a
            };
            break;
        }
    }
    [
        (v[0] - mu_star).clamp(0.0, u_cap),
        (v[1] - mu_star).clamp(0.0, u_cap),
        (v[2] - mu_star).clamp(0.0, u_cap),
        (v[3] - mu_star).clamp(0.0, u_cap),
    ]
}

#[doc = "Exact strongly-polynomial KKT solver for single-island trim QP: min 0.5*sum(b+u - mean)^2 + 0.5*reg*sum(u^2)."]
pub fn solve_trim_qp_exact(base: [f64; 4], u_max: f64, budget: f64, reg: f64) -> ([f64; 4], f64) {
    let u_cap = u_max.max(0.0);
    let b_cap = budget.max(0.0).min(4.0 * u_cap);
    if u_cap <= 1e-15 || b_cap <= 1e-15 {
        return ([0.0; 4], 0.0);
    }
    let scale = 1.0 + reg;
    let u_of = |theta: f64| -> [f64; 4] {
        [
            ((theta - base[0]) / scale).clamp(0.0, u_cap),
            ((theta - base[1]) / scale).clamp(0.0, u_cap),
            ((theta - base[2]) / scale).clamp(0.0, u_cap),
            ((theta - base[3]) / scale).clamp(0.0, u_cap),
        ]
    };
    let mut knots = [
        base[0],
        base[1],
        base[2],
        base[3],
        base[0] + scale * u_cap,
        base[1] + scale * u_cap,
        base[2] + scale * u_cap,
        base[3] + scale * u_cap,
    ];
    knots.sort_by(f64::total_cmp);
    let g_unconstrained = |theta: f64| -> f64 {
        let u = u_of(theta);
        let mean = 0.25 * (0..4).map(|p| base[p] + u[p]).sum::<f64>();
        theta - mean
    };
    let mut theta_star = knots[0];
    for pair in knots.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (ga, gb) = (g_unconstrained(a), g_unconstrained(b));
        if ga <= 1e-13 && gb >= -1e-13 {
            theta_star = if (gb - ga).abs() > 1e-15 {
                a + (-ga) * (b - a) / (gb - ga)
            } else {
                a
            };
            break;
        }
    }
    let mut u = u_of(theta_star);
    if u.iter().sum::<f64>() > b_cap + 1e-12 {
        let s_of = |theta: f64| -> f64 { u_of(theta).iter().sum() };
        for pair in knots.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (sa, sb) = (s_of(a), s_of(b));
            if sa - 1e-13 <= b_cap && sb + 1e-13 >= b_cap {
                let th = if (sb - sa).abs() > 1e-15 {
                    a + (b_cap - sa) * (b - a) / (sb - sa)
                } else {
                    a
                };
                u = u_of(th);
                break;
            }
        }
    }
    let mean = 0.25 * (0..4).map(|p| base[p] + u[p]).sum::<f64>();
    let grad = [
        (base[0] + u[0] - mean) + reg * u[0],
        (base[1] + u[1] - mean) + reg * u[1],
        (base[2] + u[2] - mean) + reg * u[2],
        (base[3] + u[3] - mean) + reg * u[3],
    ];
    let step = 0.5 / scale;
    let proj = project_bounded_budget_4(
        [
            u[0] - step * grad[0],
            u[1] - step * grad[1],
            u[2] - step * grad[2],
            u[3] - step * grad[3],
        ],
        u_cap,
        b_cap,
    );
    let kkt_res = (0..4)
        .map(|p| (u[p] - proj[p]).abs() / step)
        .fold(0.0_f64, f64::max);
    (u, kkt_res)
}

pub(super) fn quantize_trim_codes(
    base: [f64; 4],
    continuous_u: [f64; 4],
    bank: MimTrimBank,
    budget_ff: f64,
) -> ([u16; 4], [f64; 4]) {
    let max_c = bank.max_code();
    let max_sum_codes = (budget_ff / bank.lsb_ff).floor().max(0.0) as u32;
    let mut codes = [0_u16; 4];
    for p in 0..4 {
        codes[p] = (continuous_u[p] / bank.lsb_ff)
            .round()
            .clamp(0.0, f64::from(max_c)) as u16;
    }
    while codes.iter().map(|&c| u32::from(c)).sum::<u32>() > max_sum_codes {
        let best_p = (0..4)
            .filter(|&p| codes[p] > 0)
            .max_by(|&a, &b| {
                let ca = base[a] + f64::from(codes[a]) * bank.lsb_ff;
                let cb = base[b] + f64::from(codes[b]) * bank.lsb_ff;
                ca.total_cmp(&cb)
            })
            .unwrap();
        codes[best_p] -= 1;
    }
    let obj = |q: [u16; 4]| -> f64 {
        let tot = [
            base[0] + f64::from(q[0]) * bank.lsb_ff,
            base[1] + f64::from(q[1]) * bank.lsb_ff,
            base[2] + f64::from(q[2]) * bank.lsb_ff,
            base[3] + f64::from(q[3]) * bank.lsb_ff,
        ];
        let mean = 0.25 * tot.iter().sum::<f64>();
        0.25 * tot.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
            + TRIM_REG
                * q.iter()
                    .map(|&c| (f64::from(c) * bank.lsb_ff).powi(2))
                    .sum::<f64>()
    };
    let mut best_obj = obj(codes);
    for _ in 0..8 {
        let mut improved = false;
        let cur_sum: u32 = codes.iter().map(|&c| u32::from(c)).sum();
        for p in 0..4 {
            for delta in [-1_i32, 1_i32] {
                let next = i32::from(codes[p]) + delta;
                if next < 0 || next > i32::from(max_c) {
                    continue;
                }
                if (cur_sum as i32 + delta) as u32 > max_sum_codes {
                    continue;
                }
                let mut trial = codes;
                trial[p] = next as u16;
                let val = obj(trial);
                if val + 1e-12 < best_obj {
                    best_obj = val;
                    codes = trial;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
    let trim_ff = [
        f64::from(codes[0]) * bank.lsb_ff,
        f64::from(codes[1]) * bank.lsb_ff,
        f64::from(codes[2]) * bank.lsb_ff,
        f64::from(codes[3]) * bank.lsb_ff,
    ];
    (codes, trim_ff)
}

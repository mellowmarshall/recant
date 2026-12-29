#![doc = "Uniform routing-grid dimensions derived from the GF180MCU rule deck."]

use crate::gf180_rules::Gf180Rules;
use crate::rules::Layer;
use crate::shapes::Rect;

pub(crate) const MIN_METAL_AREA_UM2: f64 = 0.1444;
pub(crate) const MIN_COMP_AREA_UM2: f64 = 0.2025;
pub(crate) const MAX_TAP_DISTANCE_NM: f64 = 20_000.0;
pub(crate) const POLY_CONTACT_TO_COMP_NM: f64 = 170.0;
pub(crate) const FIELD_POLY_TO_COMP_NM: f64 = 100.0;
pub(crate) const NWELL_TO_NCOMP_NM: f64 = 430.0;
pub(crate) const NWELL_SPACE_NM: f64 = 600.0;
pub(crate) const NWELL_WIDTH_NM: f64 = 860.0;
pub(crate) const IMPLANT_MIN_NM: f64 = 400.0;
pub(crate) const TAP_IMPLANT_ENC_NM: f64 = 160.0;
pub(crate) const COMP_PAST_GATE_NM: f64 = 240.0;
pub(crate) const FUSETOP_SPACE_NM: f64 = 600.0;
pub(crate) const FUSETOP_VIA_SPACE_NM: f64 = 500.0;

#[derive(Clone, Debug)]
pub(crate) struct Tech {
    pub(crate) rules: Gf180Rules,
    pub(crate) pitch: i64,
    pub(crate) wire_half: i64,
    pub(crate) via_half: i64,
    pub(crate) contact_half: i64,
    pub(crate) land_half: i64,
}

impl Tech {
    pub(crate) fn new(rules: Gf180Rules) -> Result<Self, String> {
        let r = &rules;
        let pad = [
            r.contact_w + 2 * r.contact_m1_enc,
            r.v1_w + 2 * r.v1_m1_enc.max(r.v1_m2_enc),
            r.v2_w + 2 * r.v2_m2_enc.max(r.v2_m3_enc),
            r.v3_w + 2 * r.v3_m3_enc.max(r.v3_m4_enc),
            r.v4_w + 2 * r.v4_m4_enc,
            r.m1_w,
            r.m2_w,
            r.m3_w,
            r.m4_w,
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let space = r.m1_space.max(r.m2_space).max(r.m3_space).max(r.m4_space);
        let land = r.contact_w + 2 * r.contact_comp_enc.max(r.contact_poly_enc);
        let t = Self {
            pitch: pad + space,
            wire_half: pad / 2,
            via_half: r.v1_w / 2,
            contact_half: r.contact_w / 2,
            land_half: land / 2,
            rules,
        };
        t.check(pad)?;
        Ok(t)
    }

    fn check(&self, pad: i64) -> Result<(), String> {
        let r = &self.rules;
        let even = [pad, self.pitch, r.v1_w, r.contact_w, r.poly_w];
        if even.iter().any(|v| v % 2 != 0) || r.v1_w != r.v2_w || r.v1_w != r.v3_w {
            return Err("rule deck does not give an even uniform routing grid".into());
        }
        if self.um2(pad * pad) < MIN_METAL_AREA_UM2 - 1e-9 {
            return Err("grid pad is below the minimum metal area".into());
        }
        if self.pitch - 2 * self.land_half < r.comp_space {
            return Err("grid pitch is below the diffusion spacing".into());
        }
        if self.pitch - self.contact_half - r.poly_w / 2 < r.co_poly_space {
            return Err("grid pitch is below contact-to-gate spacing".into());
        }
        Ok(())
    }

    pub(crate) fn um2(&self, du2: i64) -> f64 {
        let um = self.rules.um(1);
        du2 as f64 * um * um
    }

    pub(crate) fn at(&self, k: i64) -> i64 {
        k * self.pitch + self.pitch / 2
    }

    pub(crate) fn metal(&self, l: usize) -> Layer {
        let y = &self.rules.layers;
        [y.m1, y.m2, y.m3, y.m4, y.m5][l]
    }

    pub(crate) fn via(&self, l: usize) -> Layer {
        let y = &self.rules.layers;
        [y.v1, y.v2, y.v3, y.v4][l]
    }

    pub(crate) fn pin_layer(&self, l: usize) -> Layer {
        let y = &self.rules.layers;
        [y.m1_pin, y.m2_pin, y.m3_pin, y.m4_pin, y.m5_pin][l]
    }

    pub(crate) fn metal_space(&self, l: usize) -> i64 {
        let r = &self.rules;
        [r.m1_space, r.m2_space, r.m3_space, r.m4_space, r.m5_space][l]
    }

    pub(crate) fn sheet_ohm(&self, l: usize) -> f64 {
        let r = &self.rules;
        [r.r_sq_m1, r.r_sq_m2, r.r_sq_m3, r.r_sq_m4, r.r_sq_m5][l]
    }

    pub(crate) fn via_ohm(&self, l: usize) -> f64 {
        let r = &self.rules;
        [r.r_v1, r.r_v2, r.r_v3, r.r_v4][l]
    }

    pub(crate) fn cap_f_per_um(&self, l: usize) -> f64 {
        let r = &self.rules;
        let af = [
            r.c_m1_per_um_af,
            r.c_m2_per_um_af,
            r.c_m3_per_um_af,
            r.c_m4_per_um_af,
            r.c_m5_per_um_af,
        ];
        af[l] * 1e-18
    }

    pub(crate) fn via_rect(&self, x: i64, y: i64) -> Rect {
        Rect::square(self.at(x), self.at(y), 2 * self.via_half)
    }

    pub(crate) fn wire(&self, a: (i64, i64), b: (i64, i64)) -> Rect {
        let h = self.wire_half;
        let r = Rect::new(self.at(a.0), self.at(a.1), self.at(b.0), self.at(b.1));
        Rect::new(r.x0 - h, r.y0 - h, r.x1 + h, r.y1 + h)
    }

    pub(crate) fn nm(&self, nm: f64) -> i64 {
        (nm / self.rules.dbu.nm(1)).round() as i64
    }
}

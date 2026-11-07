//! The cell template: where columns, actives, gate contacts and M2 tracks
//! sit, all derived from the rules ([`Rules`]).
//!
//! - Gate column `c` is centred at `x = cpp/2 + c·cpp`; the source/drain
//!   boundary `k` (between columns `k − 1` and `k`) at `x = k·cpp`.
//! - Each row has one 1-fin active band (`n_fin`, `p_fin`). A source/drain
//!   access is a V0 on the region's LISD at the band centre and an M1
//!   strip from it to a V1 on the net's M2 track.
//! - A gate access is a LIG on the gate stripe in the gate band (at least
//!   `lig_lisd_space` from both active bands, so clear of every LISD), with
//!   its V0 in the neighbouring source/drain column, flush with the LIG's
//!   far end, which is `lig_gate_space` from the next gate (as INVx1 draws
//!   its input). A stripe whose NMOS and PMOS take different nets is cut in
//!   the middle of the band; each half's LIG stays `lig_gcut_space` from
//!   the cut.
//! - Nets run on the M2 tracks of the row (`m2_track_offset`,
//!   `m2_track_pitch`), one track segment per net.

use crate::place::Row;
use crate::rules::Rules;
use crate::shapes::Rect;

/// Which side of a gate its contact's V0 sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// In the source/drain column left of the gate.
    Left,
    /// In the column right of it.
    Right,
}

/// The part of a gate stripe a contact lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Half {
    /// The whole stripe (not cut).
    Whole,
    /// The NMOS half of a cut stripe.
    N,
    /// The PMOS half of a cut stripe.
    P,
}

/// Where an access lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Site {
    /// The source/drain region at boundary `k` of a row.
    Sd(Row, usize),
    /// The gate stripe of column `c`.
    Gate(usize, Half),
}

/// The shapes of one access, given its net's track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessShapes {
    /// The M1 strip.
    pub m1: Rect,
    /// The V0.
    pub v0: Rect,
    /// The V1.
    pub v1: Rect,
    /// The LIG (gate accesses).
    pub lig: Option<Rect>,
}

/// The template's derived coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// The rules.
    pub r: Rules,
    /// Cell height in rows: the NMOS band stays in the bottom row, the
    /// PMOS band moves to the top row, and the gate band between them
    /// grows.
    pub rows: i64,
}

impl Template {
    /// The template of `r`, `rows` rows tall.
    pub fn new(r: &Rules, rows: i64) -> Template {
        Template { r: r.clone(), rows }
    }

    /// Cell height.
    pub fn height(&self) -> i64 {
        self.rows * self.r.row_height
    }

    /// The boundary between the NMOS select and the PMOS select and well.
    pub fn select_split(&self) -> i64 {
        self.rows * self.r.select_split
    }

    /// The M2 track centres of the cell.
    pub fn tracks(&self) -> Vec<i64> {
        let r = &self.r;
        (0..)
            .map(|i| r.m2_track_offset + i * r.m2_track_pitch)
            .take_while(|y| *y + r.m2_track_offset <= self.height())
            .collect()
    }

    /// Centre of gate column `c`.
    pub fn x_gate(&self, c: usize) -> i64 {
        self.r.cpp / 2 + c as i64 * self.r.cpp
    }

    /// Centre of source/drain boundary `k`.
    pub fn x_sd(&self, k: usize) -> i64 {
        k as i64 * self.r.cpp
    }

    /// The active band `[lo, hi)` of a row.
    pub fn band(&self, row: Row) -> (i64, i64) {
        match row {
            Row::N => self.r.active_span(self.r.n_fin),
            Row::P => {
                let per_row = self.r.row_height / self.r.fin_pitch;
                self.r.active_span(self.r.p_fin + (self.rows - 1) * per_row)
            }
        }
    }

    /// Centre of a row's active band.
    pub fn band_centre(&self, row: Row) -> i64 {
        let (lo, hi) = self.band(row);
        (lo + hi) / 2
    }

    /// The middle gate cut `[lo, hi)` (vertical).
    pub fn mid_cut(&self) -> (i64, i64) {
        let m = (self.band(Row::N).1 + self.band(Row::P).0) / 2;
        (m - self.r.gcut_w / 2, m - self.r.gcut_w / 2 + self.r.gcut_w)
    }

    /// The allowed range of LIG centres on a stripe part.
    pub fn lig_range(&self, half: Half) -> (i64, i64) {
        let r = &self.r;
        let lo = self.band(Row::N).1 + r.lig_lisd_space + r.lig_w / 2;
        let hi = self.band(Row::P).0 - r.lig_lisd_space - r.lig_w / 2;
        let (c0, c1) = self.mid_cut();
        match half {
            Half::Whole => (lo, hi),
            Half::N => (lo, c0 - r.lig_gcut_space - r.lig_w / 2),
            Half::P => (c1 + r.lig_gcut_space + r.lig_w / 2, hi),
        }
    }

    /// Offset of a gate contact's V0 centre from its source/drain column
    /// centre, towards the gate: the V0 is flush with the LIG's far end,
    /// which keeps `lig_gate_space` from the gate across the column.
    pub fn gate_v0_offset(&self) -> i64 {
        let r = &self.r;
        r.gate_w / 2 + r.lig_gate_space - r.cpp / 2 + r.v0_w / 2
    }

    /// The x of the M1 strip of an access at `site` (`side` for gates).
    pub fn access_x(&self, site: Site, side: Side) -> i64 {
        match site {
            Site::Sd(_, k) => self.x_sd(k),
            Site::Gate(c, _) => match side {
                Side::Left => self.x_sd(c) + self.gate_v0_offset(),
                Side::Right => self.x_sd(c + 1) - self.gate_v0_offset(),
            },
        }
    }

    /// The shapes of an access at `site` on the M2 track at `y_track`.
    pub fn access(&self, site: Site, side: Side, y_track: i64) -> AccessShapes {
        let r = &self.r;
        let x = self.access_x(site, side);
        let (y_v0, lig) = match site {
            Site::Sd(row, _) => (self.band_centre(row), None),
            Site::Gate(c, half) => {
                let (lo, hi) = self.lig_range(half);
                let y = y_track.clamp(lo, hi);
                let g = self.x_gate(c);
                let (gl, gr) = (g - r.gate_w / 2, g + r.gate_w / 2);
                let (xa, xb) = match side {
                    Side::Left => (x - r.v0_w / 2, gr + r.lig_gate_ext),
                    Side::Right => (gl - r.lig_gate_ext, x + r.v0_w / 2),
                };
                (y, Some(Rect::new(xa, y - r.lig_w / 2, xb, y + r.lig_w / 2)))
            }
        };
        let v0 = Rect::square(x, y_v0, r.v0_w);
        let v1 = Rect::square(x, y_track, r.v1_w);
        AccessShapes {
            m1: self.strip(x, &v0, &v1),
            v0,
            v1,
            lig,
        }
    }

    /// The M1 strip at `x` joining `v0` and `v1`: V1.M1.EN.1 (5 & 2) at
    /// the V1 end, V0.M1.EN.1 at the V0 end, then lengthened (about its
    /// centre) past the long-edge threshold so its sides count as long.
    fn strip(&self, x: i64, v0: &Rect, v1: &Rect) -> Rect {
        let r = &self.r;
        let lo_cap = if v1.y0 < v0.y0 {
            r.v1_m1_end_short
        } else {
            r.v0_m1_end.max(r.v1_m1_end)
        };
        let hi_cap = if v1.y1 > v0.y1 {
            r.v1_m1_end_short
        } else {
            r.v0_m1_end.max(r.v1_m1_end)
        };
        let mut lo = v0.y0.min(v1.y0) - lo_cap;
        let mut hi = v0.y1.max(v1.y1) + hi_cap;
        let min = r.m1_long + r.du(1.0);
        if hi - lo < min {
            let add = min - (hi - lo);
            lo -= add / 2;
            hi += add - add / 2;
        }
        Rect::new(x - r.m1_w / 2, lo, x + r.m1_w / 2, hi)
    }

    /// The M2 segment of a net on the track at `y` over accesses at `xs`.
    pub fn track_segment(&self, y: i64, xs: &[i64]) -> Rect {
        let r = &self.r;
        let ext = r.v1_w / 2 + r.v1_m2_end;
        let x0 = xs.iter().min().copied().unwrap_or(0) - ext;
        let x1 = xs.iter().max().copied().unwrap_or(0) + ext;
        Rect::new(x0, y - r.m2_w / 2, x1, y + r.m2_w / 2)
    }

    /// The M1 rail at `y` across a cell of width `w`.
    pub fn rail(&self, y: i64, w: i64) -> Rect {
        Rect::new(0, y - self.r.rail_w / 2, w, y + self.r.rail_w / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asap7_template() {
        let t = Template::new(&Rules::asap7(), 1);
        let nm = |v: i64| t.r.dbu.nm(v);
        assert_eq!(nm(t.gate_v0_offset()), 9.0);
        assert_eq!(nm(t.x_gate(1)), 81.0);
        let (lo, hi) = t.lig_range(Half::Whole);
        assert_eq!((nm(lo), nm(hi)), (103.0, 167.0));
        let (lo, hi) = t.lig_range(Half::N);
        assert!(lo <= hi && nm(hi) == 113.5);
        // a gate contact from the left column: LIG far end 17 nm from the
        // previous gate, V0 inside the LIG
        let a = t.access(Site::Gate(1, Half::Whole), Side::Left, t.r.du(117.0));
        let lig = a.lig.expect("lig");
        let prev_gate_right = t.x_gate(0) + t.r.gate_w / 2;
        assert_eq!(nm(lig.x0 - prev_gate_right), 17.0);
        assert!(lig.x0 <= a.v0.x0 && a.v0.x1 <= lig.x1);
        assert_eq!(nm(lig.x1 - (t.x_gate(1) + t.r.gate_w / 2)), 1.0);
        assert!(a.m1.y0 <= a.v0.y0 && a.v1.y1 <= a.m1.y1);
        let tracks: Vec<f64> = t.tracks().iter().map(|y| nm(*y)).collect();
        assert_eq!(tracks, [45.0, 81.0, 117.0, 153.0, 189.0, 225.0]);
        let t2 = Template::new(&t.r, 2);
        assert_eq!(nm(t2.band(Row::P).0), 459.0);
        assert_eq!(t2.tracks().len(), 13);
    }
}

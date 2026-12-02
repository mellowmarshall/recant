//! The cell template: where columns, actives, gate contacts and M2 tracks
//! sit, all derived from the rules ([`Rules`]).
//!
//! - Gate column `c` is centred at `x = cpp/2 + c·cpp`; the source/drain
//!   boundary `k` (between columns `k − 1` and `k`) at `x = k·cpp`.
//! - Each row has one 1-fin active band (`n_fin`, `p_fin`). A source/drain
//!   access is a V0 on the region's LISD at the band centre and an M1
//!   strip from it to a V1 on the net's M2 track.
//! - A gate access is a LIG on the gate stripe in the gate band (at least
//!   [`Template::lig_band_space`] from both active bands, so clear of
//!   every LISD), with
//!   its V0 in the neighbouring source/drain column, flush with the LIG's
//!   far end, which is `lig_gate_space` from the next gate (as INVx1 draws
//!   its input). A stripe whose NMOS and PMOS take different nets is cut in
//!   the middle of the band; each half's LIG stays `lig_gcut_space` from
//!   the cut.
//! - Nets run on the M2 tracks of the row (`m2_track_offset`,
//!   `m2_track_pitch`), one track segment per net.
//!
//! Two stacks ([`Stack`]): **tall** cells (1–3 rows, VSS at the bottom,
//! VDD at the top, the PMOS band in the top row) are for characterization;
//! they do not fit ASAP7 rows. **Placed** cells are 2 or 4 rows,
//! VSS–VDD–VSS(–VDD–VSS) as abutting ASAP7 rows (every other row flipped):
//! the NMOS band in the lowest row, the PMOS band in the second next to
//! VDD (the same fin as in the lowest row, mirrored), well and selects as
//! the rows' own. Their gate contacts sit below the VDD tie's LISD or above
//! the PMOS band. A 4-row cell's upper two rows hold no devices: their M2
//! tracks are spines, reached from the device rows over M3
//! ([`crate::negotiate`]), since no M1 strip crosses a rail.
//!
//! A **dual-band** cell ([`Stack::Dual`]) is a 4-row placed cell with
//! devices in both bands ([`Band`]): the upper band (rows 2 and 3, about
//! the upper VDD rail) is the lower band's geometry lifted by two rows
//! ([`Template::lift`]), its gates cut at the middle VSS rail and the top
//! edge. The lower band's gate contacts above its PMOS band keep
//! `lig_lisd_space` from the upper band's VSS ties, as from an abutting
//! row's.

use crate::place::{Band, Row};
use crate::rules::Rules;
use crate::schematic::{VDD, VSS};
use crate::shapes::Rect;

/// How a cell's rows stack (module notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stack {
    /// VSS at the bottom, VDD at the top, 1–3 rows.
    Tall,
    /// VSS–VDD–VSS(–VDD–VSS), 2 or 4 rows: fits abutting ASAP7 rows.
    Placed,
    /// VSS–VDD–VSS–VDD–VSS, 4 rows, devices in both bands.
    Dual,
}

/// Which side of a gate its contact's V0 sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// In the source/drain column left of the gate.
    Left,
    /// In the column right of it.
    Right,
}

/// The part of a gate stripe a contact lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Half {
    /// The whole stripe (not cut).
    Whole,
    /// The NMOS half of a cut stripe.
    N,
    /// The PMOS half of a cut stripe.
    P,
}

/// Where an access lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Site {
    /// The source/drain region at boundary `k` of a row of a band.
    Sd(Band, Row, usize),
    /// The gate stripe of column `c` of a band.
    Gate(Band, usize, Half),
}

impl Site {
    /// Its band.
    pub fn band(&self) -> Band {
        match *self {
            Site::Sd(b, ..) | Site::Gate(b, ..) => b,
        }
    }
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
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// The rules.
    pub r: Rules,
    /// Cell height in rows: the NMOS band stays in the bottom row, the
    /// PMOS band moves to the top row, and the gate band between them
    /// grows.
    pub rows: i64,
    /// The stack.
    pub stack: Stack,
}

impl Template {
    /// The tall template of `r`, `rows` rows tall.
    pub fn new(r: &Rules, rows: i64) -> Template {
        Template {
            r: r.clone(),
            rows,
            stack: Stack::Tall,
        }
    }

    /// The placed (VSS–VDD–VSS…) template of `r`, `rows` rows tall (even,
    /// so that VSS is at both edges).
    pub fn placed(r: &Rules, rows: i64) -> Template {
        Template {
            r: r.clone(),
            rows,
            stack: Stack::Placed,
        }
    }

    /// The dual-band template of `r`: 4 placed rows, devices in both
    /// bands.
    pub fn dual(r: &Rules) -> Template {
        Template {
            r: r.clone(),
            rows: 4,
            stack: Stack::Dual,
        }
    }

    /// How far `band`'s geometry sits above the lower band's.
    pub fn lift(&self, band: Band) -> i64 {
        match band {
            Band::Lower => 0,
            Band::Upper => 2 * self.r.row_height,
        }
    }

    /// The M1 rails: (centre y, net).
    pub fn rails(&self) -> Vec<(i64, &'static str)> {
        match self.stack {
            Stack::Tall => vec![(0, VSS), (self.height(), VDD)],
            Stack::Placed | Stack::Dual => (0..=self.rows)
                .map(|k| (k * self.r.row_height, if k % 2 == 0 { VSS } else { VDD }))
                .collect(),
        }
    }

    /// The heights of the gate cuts across the cell: at its edges, and at
    /// every rail of a placed cell but the VDD its gates cross (each band's
    /// in a dual-band cell).
    pub fn gate_cuts(&self) -> Vec<i64> {
        let rails = self.rails().into_iter();
        match self.stack {
            Stack::Tall => vec![0, self.height()],
            Stack::Placed => rails
                .map(|(y, _)| y)
                .filter(|y| *y != self.r.row_height)
                .collect(),
            Stack::Dual => rails.filter(|(_, n)| *n != VDD).map(|(y, _)| y).collect(),
        }
    }

    /// The rail nets on more than one rail, each with its rail count (a
    /// placed cell's two VSS rails: one pin, joined by the power grid
    /// where the cell is placed); LVS takes exactly these
    /// ([`crate::klayout::Tools::lvs`]). Empty for a tall cell.
    pub fn must_connect(&self) -> Vec<(String, usize)> {
        let rails = self.rails();
        let mut out: Vec<(String, usize)> = Vec::new();
        for (_, net) in &rails {
            let n = rails.iter().filter(|(_, m)| m == net).count();
            if n > 1 && !out.iter().any(|(m, _)| m == net) {
                out.push((net.to_string(), n));
            }
        }
        out
    }

    /// The rail a row's supply regions tie to: its centre y.
    pub fn tie_y(&self, row: Row) -> i64 {
        match (row, self.stack) {
            (Row::N, _) => 0,
            (Row::P, Stack::Tall) => self.height(),
            (Row::P, Stack::Placed | Stack::Dual) => self.r.row_height,
        }
    }

    /// The PMOS select and well spans `[lo, hi)`, low to high; NSELECT
    /// covers the rest. A placed cell has one about each VDD rail.
    pub fn p_spans(&self) -> Vec<(i64, i64)> {
        let s = self.r.select_split;
        match self.stack {
            Stack::Tall => vec![(self.rows * s, self.height())],
            Stack::Placed | Stack::Dual => self
                .rails()
                .into_iter()
                .filter(|(_, net)| *net == VDD)
                .map(|(y, _)| (y - (self.r.row_height - s), y + (self.r.row_height - s)))
                .collect(),
        }
    }

    /// The LISD of a rail tie reaches this far past the tie's V0 centre
    /// (V0.LISD.EN.2).
    pub fn tie_reach(&self) -> i64 {
        self.r.v0_w / 2 + self.r.v0_lisd_enc
    }

    /// The vertical span between the NMOS band and the nearest LISD above
    /// it (the PMOS band, or a placed cell's VDD ties).
    pub fn gate_band(&self) -> (i64, i64) {
        let hi = match self.stack {
            Stack::Tall => self.band(Row::P).0,
            Stack::Placed | Stack::Dual => self.tie_y(Row::P) - self.tie_reach(),
        };
        (self.band(Row::N).1, hi)
    }

    /// A placed cell's LIG centres above the PMOS band (to the top row
    /// edge's gate cut).
    pub fn upper_lig(&self) -> Option<(i64, i64)> {
        let r = &self.r;
        (self.stack != Stack::Tall).then(|| {
            (
                self.band(Row::P).1 + self.lig_band_space() + r.lig_w / 2,
                2 * r.row_height - r.gcut_rail - r.lig_gcut_space - r.lig_w / 2,
            )
        })
    }

    /// Cell height.
    pub fn height(&self) -> i64 {
        self.rows * self.r.row_height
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
                let fin = match self.stack {
                    Stack::Tall => self.r.p_fin + (self.rows - 1) * per_row,
                    Stack::Placed | Stack::Dual => per_row + (per_row - 1 - self.r.p_fin),
                };
                self.r.active_span(fin)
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
        let (lo, hi) = self.gate_band();
        let m = (lo + hi) / 2;
        (m - self.r.gcut_w / 2, m - self.r.gcut_w / 2 + self.r.gcut_w)
    }

    /// How far a LIG keeps from an active band's LISD, above or below it:
    /// the edge spacing, or the corner spacing where a LIG end sits just
    /// past an LISD's side (whichever is larger).
    pub fn lig_band_space(&self) -> i64 {
        self.r.lig_lisd_space.max(self.r.lig_lisd_corner)
    }

    /// The middle cut over gate column `c` of `band` alone (the drawn cut
    /// covers a run of cut stripes: these pieces, abutting).
    pub fn mid_cut_at(&self, band: Band, c: usize) -> Rect {
        let (c0, c1) = self.mid_cut();
        let (reach, up) = (self.r.gate_w / 2 + self.r.gcut_gate_ext, self.lift(band));
        Rect::new(
            self.x_gate(c) - reach,
            c0 + up,
            self.x_gate(c) + reach,
            c1 + up,
        )
    }

    /// The allowed range of LIG centres on a stripe part.
    pub fn lig_range(&self, half: Half) -> (i64, i64) {
        let r = &self.r;
        let (band_lo, band_hi) = self.gate_band();
        let lo = band_lo + self.lig_band_space() + r.lig_w / 2;
        let hi = band_hi - self.lig_band_space() - r.lig_w / 2;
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
            Site::Sd(_, _, k) => self.x_sd(k),
            Site::Gate(_, c, _) => match side {
                Side::Left => self.x_sd(c) + self.gate_v0_offset(),
                Side::Right => self.x_sd(c + 1) - self.gate_v0_offset(),
            },
        }
    }

    /// The shapes of an access at `site` on the M2 track at `y_track`: an
    /// upper band's, the lower band's access lifted ([`Template::lift`]).
    pub fn access(&self, site: Site, side: Side, y_track: i64) -> AccessShapes {
        let up = self.lift(site.band());
        let a = self.lower_access(site, side, y_track - up);
        let lift = |s: Rect| Rect::new(s.x0, s.y0 + up, s.x1, s.y1 + up);
        AccessShapes {
            m1: lift(a.m1),
            v0: lift(a.v0),
            v1: lift(a.v1),
            lig: a.lig.map(lift),
        }
    }

    /// The shapes of an access at `site` in the lower band's frame.
    fn lower_access(&self, site: Site, side: Side, y_track: i64) -> AccessShapes {
        let r = &self.r;
        let x = self.access_x(site, side);
        let (y_v0, lig) = match site {
            Site::Sd(_, row, _) => (self.band_centre(row), None),
            Site::Gate(_, c, half) => {
                let (lo, hi) = match self.upper_lig() {
                    Some(up) if half != Half::N && y_track > self.band(Row::P).1 => up,
                    _ => self.lig_range(half),
                };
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

    /// The M2 followpin the power grid draws over the rail at `y`, across a
    /// cell of width `w` (`m2_followpin_*`: no cell shape, a keep-out).
    pub fn followpin(&self, y: i64, w: i64) -> Rect {
        let (fw, off) = (self.r.m2_followpin_w, self.r.m2_followpin_offset);
        Rect::new(0, y + off - fw / 2, w, y + off - fw / 2 + fw)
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
        assert_eq!((nm(lo), nm(hi)), (104.0, 166.0));
        let (lo, hi) = t.lig_range(Half::N);
        assert!(lo <= hi && nm(hi) == 113.5);
        // a gate contact from the left column: LIG far end 17 nm from the
        // previous gate, V0 inside the LIG
        let a = t.access(
            Site::Gate(Band::Lower, 1, Half::Whole),
            Side::Left,
            t.r.du(117.0),
        );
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
        // placed: the PMOS fin two fins above VDD (as two below it in the
        // lower row), gate contacts below the VDD tie's LISD
        let p = Template::placed(&t.r, 2);
        assert_eq!(nm(p.band(Row::P).0), 324.0);
        let rh = p.r.row_height;
        assert_eq!(p.band(Row::P).0 - rh, rh - t.band(Row::P).1);
        assert_eq!(p.band(Row::P).1 - rh, rh - t.band(Row::P).0);
        assert_eq!(p.rails().len(), 3);
        let (_, hi) = p.lig_range(Half::Whole);
        assert_eq!(nm(hi), 235.0);
        assert_eq!(
            p.p_spans(),
            [(t.r.select_split, 2 * t.r.row_height - t.r.select_split)]
        );
        assert_eq!(p.must_connect(), [("vss".to_string(), 2)]);
        // 4 rows: VSS–VDD–VSS–VDD–VSS, a well about each VDD, gates cut at
        // every rail but the device rows' VDD
        let p4 = Template::placed(&t.r, 4);
        assert_eq!(
            p4.must_connect(),
            [("vss".to_string(), 3), ("vdd".to_string(), 2)]
        );
        assert_eq!(p4.p_spans()[1], (5 * rh / 2, 7 * rh / 2));
        assert_eq!(p4.gate_cuts(), [0, 2 * rh, 3 * rh, 4 * rh]);
        assert_eq!(p4.upper_lig(), p.upper_lig());
        // dual-band: gates cut at the VSS rails only; the upper band's
        // access is the lower band's two rows up; the lower band's
        // highest gate contact keeps LIG.LISD.S.7 from the upper band's
        // VSS tie
        let d = Template::dual(&t.r);
        assert_eq!(d.gate_cuts(), [0, 2 * rh, 4 * rh]);
        assert_eq!((d.rails(), d.p_spans()), (p4.rails(), p4.p_spans()));
        let (lo, up) = (
            Site::Gate(Band::Lower, 3, Half::P),
            Site::Gate(Band::Upper, 3, Half::P),
        );
        let (a, b) = (
            d.access(lo, Side::Right, 9 * rh / 5),
            d.access(up, Side::Right, 19 * rh / 5),
        );
        assert_eq!(
            b.lig.map(|g| g.y0 - a.lig.map_or(0, |h| h.y0)),
            Some(2 * rh)
        );
        assert_eq!((b.m1.x0, b.v0.y0 - a.v0.y0), (a.m1.x0, 2 * rh));
        let top = d.upper_lig().map_or(0, |u| u.1) + d.r.lig_w / 2;
        assert_eq!(nm(2 * rh - d.tie_reach() - top), 15.0);
        assert!(2 * rh - d.tie_reach() - top >= d.lig_band_space());
        assert!(t2.must_connect().is_empty());
        // the placed buffer: 8 CPP (6 device columns and 2 dummies), 2 rows
        use recant_spice::{asap7::Flavor, s2lal::Cell};
        let g = crate::generate_placed(&t.r, Cell::Buffer, Flavor::Sram).expect("placed");
        assert_eq!((g.layout.width / t.r.cpp, g.layout.height), (8, 2 * rh));
    }
}

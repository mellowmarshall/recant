//! A GDSII stream writer for one cell (the records KLayout and every GDS
//! reader need: HEADER, BGNLIB, LIBNAME, UNITS, BGNSTR, STRNAME, BOUNDARY,
//! TEXT, ENDSTR, ENDLIB).

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::Dbu;
use crate::shapes::Layout;

/// GDSII 8-byte real (excess-64 base-16).
fn real8(v: f64) -> [u8; 8] {
    if v == 0.0 {
        return [0; 8];
    }
    let (sign, mut m) = if v < 0.0 { (0x80u8, -v) } else { (0, v) };
    let mut e: i32 = 64;
    while m >= 1.0 {
        m /= 16.0;
        e += 1;
    }
    while m < 1.0 / 16.0 {
        m *= 16.0;
        e -= 1;
    }
    let mant = (m * 2f64.powi(56)).round() as u64;
    let mut out = [0u8; 8];
    out[0] = sign | e as u8;
    out[1..].copy_from_slice(&mant.to_be_bytes()[1..]);
    out
}

pub(crate) struct Stream(Vec<u8>);

impl Stream {
    pub(crate) fn library(dbu: Dbu) -> Self {
        let mut s = Stream(Vec::new());
        s.i16s(0x00, &[600]);
        s.i16s(0x01, &DATE);
        s.text(0x02, "recant");
        let um = dbu.um();
        let mut units = Vec::new();
        units.extend(real8(um));
        units.extend(real8(um * 1e-6));
        s.rec(0x03, 5, &units);
        s
    }

    pub(crate) fn structure(&mut self, name: &str) {
        self.i16s(0x05, &DATE);
        self.text(0x06, name);
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        self.none(0x04);
        self.0
    }

    fn rec(&mut self, kind: u8, dtype: u8, data: &[u8]) {
        let len = u16::try_from(4 + data.len()).expect("GDSII record length");
        self.0.extend(len.to_be_bytes());
        self.0.extend([kind, dtype]);
        self.0.extend(data);
    }
    pub(crate) fn i16s(&mut self, kind: u8, v: &[i16]) {
        let d: Vec<u8> = v.iter().flat_map(|x| x.to_be_bytes()).collect();
        self.rec(kind, 2, &d);
    }
    pub(crate) fn bitarray(&mut self, kind: u8, bits: u16) {
        self.rec(kind, 1, &bits.to_be_bytes());
    }
    pub(crate) fn i32s(&mut self, kind: u8, v: &[i32]) {
        let d: Vec<u8> = v.iter().flat_map(|x| x.to_be_bytes()).collect();
        self.rec(kind, 3, &d);
    }
    pub(crate) fn text(&mut self, kind: u8, s: &str) {
        let mut d = s.as_bytes().to_vec();
        if d.len() % 2 == 1 {
            d.push(0);
        }
        self.rec(kind, 6, &d);
    }
    pub(crate) fn none(&mut self, kind: u8) {
        self.rec(kind, 0, &[]);
    }
}

const DATE: [i16; 12] = [2026, 1, 1, 0, 0, 0, 2026, 1, 1, 0, 0, 0];

/// The GDSII bytes of `layout` (one structure, library `recant`), with
/// database unit `dbu`, failing cleanly if `dbu` is invalid or any coordinate overflows `i32`.
pub fn try_write(layout: &Layout, dbu: Dbu) -> Result<Vec<u8>, String> {
    if dbu.num <= 0 || dbu.den <= 0 {
        return Err(format!("invalid GDSII DBU {}/{}", dbu.num, dbu.den));
    }
    let mut s = Stream::library(dbu);
    s.try_layout(layout)?;
    Ok(s.finish())
}

/// The GDSII bytes of `layout` (one structure, library `recant`), with
/// database unit `dbu`. Coordinates must fit in 32 bits.
pub fn write(layout: &Layout, dbu: Dbu) -> Vec<u8> {
    try_write(layout, dbu).expect("coordinate fits in 32 bits")
}

/// A hierarchical structure reference (`SREF`) placed inside a parent GDSII cell.
#[derive(Debug, Clone, PartialEq)]
pub struct CellRef {
    /// Target child structure name (`SNAME`).
    pub cell: String,
    /// Placement origin x in database units.
    pub x: i64,
    /// Placement origin y in database units.
    pub y: i64,
    /// Mirror across the X axis (`STRANS` bit 15) for abutting flipped standard-cell rows.
    pub reflect_x: bool,
    /// Counter-clockwise rotation angle in degrees (`0.0`, `90.0`, `180.0`, `270.0`).
    pub angle_deg: f64,
}

/// One structure in a hierarchical GDSII library: local shapes plus child `SREF` instances.
#[derive(Debug, Clone, PartialEq)]
pub struct GdsCell {
    /// Local polygons, labels, and bounding box.
    pub layout: Layout,
    /// Child structure placements.
    pub refs: Vec<CellRef>,
}

/// Multi-cell hierarchical GDSII library rooted at `top`.
#[derive(Debug, Clone, PartialEq)]
pub struct HierarchicalGds {
    /// Top-level structure name.
    pub top: String,
    /// All cell definitions (leaves and intermediate/top structures).
    pub cells: Vec<GdsCell>,
}

fn check_acyclic(
    name: &str,
    by_name: &BTreeMap<&str, &GdsCell>,
    visiting: &mut BTreeSet<String>,
    visited: &mut BTreeSet<String>,
) -> Result<(), String> {
    if visited.contains(name) {
        return Ok(());
    }
    if !visiting.insert(name.to_string()) {
        return Err(format!("hierarchical GDS cycle at cell {name:?}"));
    }
    let cell = by_name
        .get(name)
        .ok_or_else(|| format!("missing hierarchical GDS cell {name:?}"))?;
    for r in &cell.refs {
        check_acyclic(&r.cell, by_name, visiting, visited)?;
    }
    visiting.remove(name);
    visited.insert(name.to_string());
    Ok(())
}

/// Serialize a validated multi-cell hierarchical GDSII binary stream using `SREF` instances.
pub fn write_hierarchical(hier: &HierarchicalGds, dbu: Dbu) -> Result<Vec<u8>, String> {
    if dbu.num <= 0 || dbu.den <= 0 {
        return Err(format!("invalid GDSII DBU {}/{}", dbu.num, dbu.den));
    }
    let mut by_name: BTreeMap<&str, &GdsCell> = BTreeMap::new();
    for cell in &hier.cells {
        if cell.layout.name.is_empty()
            || cell.layout.name.len() > 128
            || cell
                .layout
                .name
                .bytes()
                .any(|b| !(0x21..=0x7E).contains(&b))
        {
            return Err(format!("invalid GDS cell name {:?}", cell.layout.name));
        }
        if by_name.insert(cell.layout.name.as_str(), cell).is_some() {
            return Err(format!("duplicate GDS cell {:?}", cell.layout.name));
        }
    }
    if !by_name.contains_key(hier.top.as_str()) {
        return Err(format!("top GDS cell {:?} not defined", hier.top));
    }
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for &name in by_name.keys() {
        check_acyclic(name, &by_name, &mut visiting, &mut visited)?;
    }

    let mut s = Stream::library(dbu);
    for cell in &hier.cells {
        s.cell_with_refs(cell)?;
    }
    Ok(s.finish())
}

impl Stream {
    pub(crate) fn try_layout(&mut self, layout: &Layout) -> Result<(), String> {
        self.structure(&layout.name);
        self.emit_body(layout)?;
        self.none(0x07);
        Ok(())
    }

    pub(crate) fn layout(&mut self, layout: &Layout) {
        self.try_layout(layout).expect("coordinate fits in 32 bits");
    }

    fn emit_body(&mut self, layout: &Layout) -> Result<(), String> {
        let c = |v: i64| i32::try_from(v).map_err(|_| format!("GDSII coordinate overflow: {v}"));
        for (layer, r) in &layout.rects {
            self.none(0x08);
            self.i16s(0x0D, &[layer.0 as i16]);
            self.i16s(0x0E, &[layer.1 as i16]);
            let (x0, y0, x1, y1) = (c(r.x0)?, c(r.y0)?, c(r.x1)?, c(r.y1)?);
            self.i32s(0x10, &[x0, y0, x1, y0, x1, y1, x0, y1, x0, y0]);
            self.none(0x11);
        }
        for l in &layout.labels {
            self.none(0x0C);
            self.i16s(0x0D, &[l.layer.0 as i16]);
            self.i16s(0x16, &[l.layer.1 as i16]);
            self.i32s(0x10, &[c(l.x)?, c(l.y)?]);
            self.text(0x19, &l.text);
            self.none(0x11);
        }
        Ok(())
    }

    fn cell_with_refs(&mut self, cell: &GdsCell) -> Result<(), String> {
        self.structure(&cell.layout.name);
        self.emit_body(&cell.layout)?;
        for r in &cell.refs {
            if !r.angle_deg.is_finite() {
                return Err(format!("non-finite SREF angle_deg: {}", r.angle_deg));
            }
            let x = i32::try_from(r.x).map_err(|_| format!("SREF x overflow: {}", r.x))?;
            let y = i32::try_from(r.y).map_err(|_| format!("SREF y overflow: {}", r.y))?;
            self.none(0x0A);
            self.text(0x12, &r.cell);
            if r.reflect_x || r.angle_deg != 0.0 {
                let flags: u16 = if r.reflect_x { 0x8000 } else { 0x0000 };
                self.bitarray(0x1A, flags);
                if r.angle_deg != 0.0 {
                    let ang = real8(r.angle_deg);
                    self.rec(0x1C, 5, &ang);
                }
            }
            self.i32s(0x10, &[x, y]);
            self.none(0x11);
        }
        self.none(0x07);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_records(bytes: &[u8]) -> Vec<(u8, u8, Vec<u8>)> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < bytes.len() {
            let len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            assert!(len >= 4 && i + len <= bytes.len());
            out.push((bytes[i + 2], bytes[i + 3], bytes[i + 4..i + len].to_vec()));
            i += len;
        }
        out
    }

    fn empty_layout(name: &str) -> Layout {
        Layout {
            name: name.to_string(),
            width: 0,
            height: 0,
            rects: Vec::new(),
            labels: Vec::new(),
        }
    }

    #[test]
    fn real8_encodes_gds_units() {
        assert_eq!(
            real8(1e-3),
            [0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0]
        );
        assert_eq!(real8(1.0), [0x41, 0x10, 0, 0, 0, 0, 0, 0]);
        assert_eq!(real8(0.0), [0; 8]);
    }

    #[test]
    fn hierarchical_sref_emits_spec_strans_bitarray_and_angle() {
        let hier = HierarchicalGds {
            top: "top".into(),
            cells: vec![
                GdsCell {
                    layout: empty_layout("leaf"),
                    refs: Vec::new(),
                },
                GdsCell {
                    layout: empty_layout("top"),
                    refs: vec![
                        CellRef {
                            cell: "leaf".into(),
                            x: 100,
                            y: -200,
                            reflect_x: true,
                            angle_deg: 90.0,
                        },
                        CellRef {
                            cell: "leaf".into(),
                            x: 300,
                            y: 400,
                            reflect_x: false,
                            angle_deg: 180.0,
                        },
                    ],
                },
            ],
        };
        let bytes = write_hierarchical(&hier, Dbu { num: 5, den: 1 }).expect("gds");
        let recs = decode_records(&bytes);
        let sref0 = recs
            .iter()
            .position(|(k, d, _)| *k == 0x0A && *d == 0x00)
            .expect("first SREF");
        assert_eq!(recs[sref0], (0x0A, 0x00, vec![]));
        assert_eq!(recs[sref0 + 1], (0x12, 0x06, b"leaf".to_vec()));
        assert_eq!(recs[sref0 + 2], (0x1A, 0x01, vec![0x80, 0x00]));
        assert_eq!(recs[sref0 + 3], (0x1C, 0x05, real8(90.0).to_vec()));
        let mut want_xy = Vec::new();
        want_xy.extend_from_slice(&100i32.to_be_bytes());
        want_xy.extend_from_slice(&(-200i32).to_be_bytes());
        assert_eq!(recs[sref0 + 4], (0x10, 0x03, want_xy));
        assert_eq!(recs[sref0 + 5], (0x11, 0x00, vec![]));

        let sref1 = sref0 + 6;
        assert_eq!(recs[sref1], (0x0A, 0x00, vec![]));
        assert_eq!(recs[sref1 + 2], (0x1A, 0x01, vec![0x00, 0x00]));
        assert_eq!(recs[sref1 + 3], (0x1C, 0x05, real8(180.0).to_vec()));
    }

    #[test]
    fn hierarchical_gds_rejects_non_finite_angles_and_invalid_dbu() {
        for bad_angle in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let hier = HierarchicalGds {
                top: "top".into(),
                cells: vec![
                    GdsCell {
                        layout: empty_layout("leaf"),
                        refs: Vec::new(),
                    },
                    GdsCell {
                        layout: empty_layout("top"),
                        refs: vec![CellRef {
                            cell: "leaf".into(),
                            x: 0,
                            y: 0,
                            reflect_x: false,
                            angle_deg: bad_angle,
                        }],
                    },
                ],
            };
            assert!(write_hierarchical(&hier, Dbu { num: 5, den: 1 }).is_err());
        }
        let valid = HierarchicalGds {
            top: "leaf".into(),
            cells: vec![GdsCell {
                layout: empty_layout("leaf"),
                refs: Vec::new(),
            }],
        };
        assert!(write_hierarchical(&valid, Dbu { num: 0, den: 1 }).is_err());

        let mut overflow_rect = empty_layout("overflow_rect");
        overflow_rect.rects.push((
            crate::rules::Layer(34, 0),
            crate::shapes::Rect::new(0, 0, i64::from(i32::MAX) + 10, 100),
        ));
        assert!(try_write(&overflow_rect, Dbu { num: 5, den: 1 }).is_err());
        assert!(try_write(&empty_layout("ok"), Dbu { num: 0, den: 1 }).is_err());
        let bad_coords = HierarchicalGds {
            top: "overflow_rect".into(),
            cells: vec![GdsCell {
                layout: overflow_rect,
                refs: Vec::new(),
            }],
        };
        assert!(write_hierarchical(&bad_coords, Dbu { num: 5, den: 1 }).is_err());
    }
}

#![doc = "Fail-closed GDSII stream reader and hierarchy flattener for Manhattan layouts."]

use std::collections::BTreeMap;

use crate::rules::{Dbu, Layer};
use crate::shapes::{Label, Rect};

const MAX_DEPTH: usize = 16;
const MAX_FLAT_RECTS: usize = 20_000_000;

#[doc = "One child placement read from a GDSII structure."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GdsRef {
    #[doc = "Child structure name."]
    pub cell: String,
    #[doc = "Placement origin x."]
    pub x: i64,
    #[doc = "Placement origin y."]
    pub y: i64,
    #[doc = "Mirror about the x axis before rotation."]
    pub mirror: bool,
    #[doc = "Counter-clockwise quarter turns."]
    pub quarter_turns: u8,
}

#[doc = "One structure read from a GDSII stream."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GdsStruct {
    #[doc = "Rectangles by layer; Manhattan polygons are split into rectangles."]
    pub rects: Vec<(Layer, Rect)>,
    #[doc = "Text labels."]
    pub labels: Vec<Label>,
    #[doc = "Child placements."]
    pub refs: Vec<GdsRef>,
}

#[doc = "All structures of a GDSII stream."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GdsFile {
    #[doc = "Structures by name."]
    pub cells: BTreeMap<String, GdsStruct>,
}

fn real8(b: &[u8]) -> f64 {
    let mant = b[1..8]
        .iter()
        .fold(0u64, |acc, &x| (acc << 8) | u64::from(x));
    let mag = mant as f64 / 2f64.powi(56) * 16f64.powi(i32::from(b[0] & 0x7f) - 64);
    if b[0] & 0x80 != 0 { -mag } else { mag }
}

fn i16_at(d: &[u8]) -> Result<i16, String> {
    match d {
        [a, b, ..] => Ok(i16::from_be_bytes([*a, *b])),
        _ => Err("short GDSII integer record".into()),
    }
}

#[doc = "Factor from file database units to `dbu`; both UNITS values must describe a micrometre user unit."]
fn unit_scale(d: &[u8], dbu: Dbu) -> Result<f64, String> {
    let (Some(user), Some(metres)) = (d.get(..8), d.get(8..16)) else {
        return Err("short GDSII UNITS record".into());
    };
    let (user, metres) = (real8(user), real8(metres));
    if user <= 0.0 || metres <= 0.0 || (metres / (user * 1e-6) - 1.0).abs() > 1e-9 {
        return Err(format!(
            "GDSII UNITS are inconsistent: {user:e} um and {metres:e} m per database unit"
        ));
    }
    Ok(metres / (dbu.um() * 1e-6))
}

fn points(d: &[u8], scale: Option<f64>) -> Result<Vec<(i64, i64)>, String> {
    let scale = scale.ok_or("GDSII geometry before UNITS")?;
    if d.is_empty() || !d.len().is_multiple_of(8) {
        return Err("bad GDSII XY record length".into());
    }
    let int = |b: &[u8]| -> Result<i64, String> {
        let v = f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])) * scale;
        if (v - v.round()).abs() > 1e-4 {
            return Err(format!("GDSII coordinate {v} is off the rule-deck grid"));
        }
        Ok(v.round() as i64)
    };
    let pairs = d.as_chunks::<8>().0.iter();
    pairs.map(|c| Ok((int(&c[..4])?, int(&c[4..])?))).collect()
}

fn text(d: &[u8]) -> Result<String, String> {
    let end = d.iter().position(|&b| b == 0).unwrap_or(d.len());
    std::str::from_utf8(&d[..end])
        .map(str::to_string)
        .map_err(|_| "non-UTF-8 GDSII string".into())
}

fn polygon_rects(pts: &[(i64, i64)]) -> Result<Vec<Rect>, String> {
    if pts.len() < 5 || pts.first() != pts.last() {
        return Err("open or degenerate GDSII boundary".into());
    }
    if pts.windows(2).any(|w| w[0].0 != w[1].0 && w[0].1 != w[1].1) {
        return Err("non-Manhattan GDSII boundary".into());
    }
    let mut ys: Vec<i64> = pts.iter().map(|p| p.1).collect();
    ys.sort_unstable();
    ys.dedup();
    let mut out: Vec<Rect> = Vec::new();
    for y in ys.windows(2) {
        let mut xs: Vec<i64> = pts
            .windows(2)
            .filter(|w| {
                w[0].0 == w[1].0 && w[0].1.min(w[1].1) <= y[0] && w[0].1.max(w[1].1) >= y[1]
            })
            .map(|w| w[0].0)
            .collect();
        xs.sort_unstable();
        for x in xs.as_chunks::<2>().0.iter().filter(|x| x[0] != x[1]) {
            out.push(Rect::new(x[0], y[0], x[1], y[1]));
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Element {
    kind: u8,
    layer: u16,
    datatype: u16,
    pts: Vec<(i64, i64)>,
    text: String,
    mirror: bool,
    angle: f64,
}

impl Element {
    fn close(self, cell: &mut GdsStruct) -> Result<(), String> {
        let layer = Layer(self.layer, self.datatype);
        let origin = self.pts.first().copied();
        match self.kind {
            0x08 => {
                for r in polygon_rects(&self.pts)? {
                    cell.rects.push((layer, r));
                }
            }
            0x0c => {
                let (x, y) = origin.ok_or("GDSII text without XY")?;
                cell.labels.push(Label {
                    layer,
                    x,
                    y,
                    text: self.text,
                });
            }
            0x0a => {
                let (x, y) = origin.ok_or("GDSII reference without XY")?;
                let turns = self.angle / 90.0;
                if (turns - turns.round()).abs() > 1e-9 {
                    return Err(format!("non-orthogonal GDSII angle {}", self.angle));
                }
                cell.refs.push(GdsRef {
                    cell: self.text,
                    x,
                    y,
                    mirror: self.mirror,
                    quarter_turns: (turns.round() as i64).rem_euclid(4) as u8,
                });
            }
            k => return Err(format!("unsupported GDSII element 0x{k:02x}")),
        }
        Ok(())
    }
}

#[doc = "Parse a Manhattan GDSII stream into database units `dbu`, rescaling by its UNITS record and rejecting off-grid coordinates."]
pub fn read_gds(bytes: &[u8], dbu: Dbu) -> Result<GdsFile, String> {
    let mut file = GdsFile::default();
    let mut cur: Option<(String, GdsStruct)> = None;
    let mut elem: Option<Element> = None;
    let mut ended = false;
    let mut scale = None;
    let mut i = 0usize;
    while i + 4 <= bytes.len() && !ended {
        let len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if len < 4 || i + len > bytes.len() {
            return Err(format!("truncated GDSII record at byte {i}"));
        }
        let (kind, d) = (bytes[i + 2], &bytes[i + 4..i + len]);
        i += len;
        match (kind, elem.as_mut()) {
            (0x03, _) => scale = Some(unit_scale(d, dbu)?),
            (0x05, _) => cur = Some((String::new(), GdsStruct::default())),
            (0x06, _) => cur.as_mut().ok_or("STRNAME outside structure")?.0 = text(d)?,
            (0x07, _) => {
                let (name, cell) = cur.take().ok_or("ENDSTR outside structure")?;
                if file.cells.insert(name.clone(), cell).is_some() {
                    return Err(format!("duplicate GDSII structure {name:?}"));
                }
            }
            (0x08 | 0x09 | 0x0a | 0x0b | 0x0c | 0x15 | 0x2d, None) => {
                elem = Some(Element {
                    kind,
                    ..Element::default()
                });
            }
            (0x0d, Some(e)) => e.layer = i16_at(d)? as u16,
            (0x0e | 0x16, Some(e)) => e.datatype = i16_at(d)? as u16,
            (0x10, Some(e)) => e.pts = points(d, scale)?,
            (0x12 | 0x19, Some(e)) => e.text = text(d)?,
            (0x1a, Some(e)) => {
                let flags = i16_at(d)? as u16;
                if flags & 0x7fff != 0 {
                    return Err("unsupported absolute GDSII transform".into());
                }
                e.mirror = flags & 0x8000 != 0;
            }
            (0x1b, Some(_)) => {
                if d.len() < 8 || (real8(d) - 1.0).abs() > 1e-12 {
                    return Err("unsupported GDSII magnification".into());
                }
            }
            (0x1c, Some(e)) => e.angle = d.get(..8).map(real8).ok_or("short GDSII ANGLE")?,
            (0x11, _) => {
                let e = elem.take().ok_or("ENDEL without element")?;
                e.close(&mut cur.as_mut().ok_or("element outside structure")?.1)?;
            }
            (0x04, _) => ended = true,
            _ => {}
        }
    }
    if !ended || cur.is_some() || elem.is_some() {
        return Err("GDSII stream has no clean ENDLIB".into());
    }
    Ok(file)
}

fn transform(r: &GdsRef, x: i64, y: i64) -> (i64, i64) {
    let y = if r.mirror { -y } else { y };
    let (x, y) = match r.quarter_turns {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    };
    (x + r.x, y + r.y)
}

impl GdsFile {
    #[doc = "Structure `name`, or an error naming it."]
    pub fn cell(&self, name: &str) -> Result<&GdsStruct, String> {
        self.cells
            .get(name)
            .ok_or_else(|| format!("missing GDSII structure {name:?}"))
    }

    #[doc = "Flatten `name` through every reference into one structure without references."]
    pub fn flatten(&self, name: &str) -> Result<GdsStruct, String> {
        self.flatten_at(name, 0)
    }

    fn flatten_at(&self, name: &str, depth: usize) -> Result<GdsStruct, String> {
        if depth > MAX_DEPTH {
            return Err(format!("GDSII hierarchy deeper than {MAX_DEPTH}"));
        }
        let cell = self.cell(name)?;
        let mut out = GdsStruct {
            rects: cell.rects.clone(),
            labels: cell.labels.clone(),
            refs: Vec::new(),
        };
        let mut flat: BTreeMap<&str, GdsStruct> = BTreeMap::new();
        for r in &cell.refs {
            if !flat.contains_key(r.cell.as_str()) {
                flat.insert(&r.cell, self.flatten_at(&r.cell, depth + 1)?);
            }
            let child = &flat[r.cell.as_str()];
            out.rects.extend(child.rects.iter().map(|(l, b)| {
                let (xa, ya) = transform(r, b.x0, b.y0);
                let (xb, yb) = transform(r, b.x1, b.y1);
                (*l, Rect::new(xa, ya, xb, yb))
            }));
            if out.rects.len() > MAX_FLAT_RECTS {
                return Err("flattened GDSII exceeds the shape limit".into());
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gds::{CellRef, GdsCell, HierarchicalGds, write_hierarchical};
    use crate::shapes::Layout;

    const DBU: Dbu = Dbu { num: 5, den: 1 };

    #[test]
    fn written_hierarchy_reads_back_with_transforms_applied() {
        let leaf = Layout {
            name: "leaf".into(),
            rects: vec![(Layer(34, 0), Rect::new(0, 0, 10, 4))],
            ..Layout::default()
        };
        let top = Layout {
            name: "top".into(),
            ..Layout::default()
        };
        let place = |x, reflect_x, angle_deg| CellRef {
            cell: "leaf".into(),
            x,
            y: 50,
            reflect_x,
            angle_deg,
        };
        let hier = HierarchicalGds {
            top: "top".into(),
            cells: vec![
                GdsCell {
                    layout: leaf,
                    refs: Vec::new(),
                },
                GdsCell {
                    layout: top,
                    refs: vec![place(100, false, 0.0), place(200, true, 90.0)],
                },
            ],
        };
        let bytes = write_hierarchical(&hier, DBU).unwrap();
        let flat = read_gds(&bytes, DBU).unwrap().flatten("top").unwrap();
        let got: Vec<Rect> = flat.rects.iter().map(|r| r.1).collect();
        assert_eq!(
            got,
            [Rect::new(100, 50, 110, 54), Rect::new(200, 50, 204, 60)]
        );
        assert!(read_gds(&bytes[..bytes.len() - 4], DBU).is_err());
    }

    fn with_units(bytes: &[u8], user: f64, metres: f64) -> Vec<u8> {
        let real = |v: f64| {
            let mut exp = 64;
            let mut m = v;
            while m > 0.0 && m < 1.0 / 16.0 {
                m *= 16.0;
                exp -= 1;
            }
            let mut out = ((m * 2f64.powi(56)).round() as u64).to_be_bytes();
            out[0] = exp;
            out
        };
        let at = bytes.windows(4).position(|w| w == [0, 20, 3, 5]).unwrap() + 4;
        let mut out = bytes.to_vec();
        out[at..at + 8].copy_from_slice(&real(user));
        out[at + 8..at + 16].copy_from_slice(&real(metres));
        out
    }

    #[test]
    fn units_record_scales_geometry_and_halved_units_are_caught() {
        let leaf = Layout {
            name: "leaf".into(),
            rects: vec![(Layer(34, 0), Rect::new(0, 0, 10, 35))],
            ..Layout::default()
        };
        let bytes = crate::gds::try_write(&leaf, DBU).unwrap();
        let rect = |b: &[u8]| read_gds(b, DBU).map(|f| f.cells["leaf"].rects[0].1);
        assert_eq!(rect(&with_units(&bytes, 5e-3, 5e-9)), rect(&bytes));
        let halved = rect(&with_units(&bytes, 5e-3, 2.5e-9)).unwrap_err();
        assert!(halved.contains("inconsistent"), "{halved}");
        let off_grid = rect(&with_units(&bytes, 2.5e-3, 2.5e-9)).unwrap_err();
        assert!(off_grid.contains("off the rule-deck grid"), "{off_grid}");
        let fine = rect(&with_units(&bytes, 1e-3, 1e-9)).unwrap();
        assert_eq!(fine, Rect::new(0, 0, 2, 7));
        assert!(rect(&with_units(&bytes, 0.0, 0.0)).is_err());
    }

    #[test]
    fn manhattan_polygons_split_and_slanted_polygons_fail() {
        let ell = [(0, 0), (10, 0), (10, 4), (4, 4), (4, 9), (0, 9), (0, 0)];
        let rects = polygon_rects(&ell).unwrap();
        assert_eq!(rects, [Rect::new(0, 0, 10, 4), Rect::new(0, 4, 4, 9)]);
        assert!(polygon_rects(&[(0, 0), (9, 0), (5, 5), (0, 5), (0, 0)]).is_err());
    }
}

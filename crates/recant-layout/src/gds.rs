//! A GDSII stream writer for one cell (the records KLayout and every GDS
//! reader need: HEADER, BGNLIB, LIBNAME, UNITS, BGNSTR, STRNAME, BOUNDARY,
//! TEXT, ENDSTR, ENDLIB).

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
/// database unit `dbu`. Coordinates must fit in 32 bits.
pub fn write(layout: &Layout, dbu: Dbu) -> Vec<u8> {
    let mut s = Stream::library(dbu);
    s.layout(layout);
    s.finish()
}

impl Stream {
    pub(crate) fn layout(&mut self, layout: &Layout) {
        self.structure(&layout.name);
        let c = |v: i64| i32::try_from(v).expect("coordinate fits in 32 bits");
        for (layer, r) in &layout.rects {
            self.none(0x08);
            self.i16s(0x0D, &[layer.0 as i16]);
            self.i16s(0x0E, &[layer.1 as i16]);
            self.i32s(
                0x10,
                &[
                    c(r.x0),
                    c(r.y0),
                    c(r.x1),
                    c(r.y0),
                    c(r.x1),
                    c(r.y1),
                    c(r.x0),
                    c(r.y1),
                    c(r.x0),
                    c(r.y0),
                ],
            );
            self.none(0x11);
        }
        for l in &layout.labels {
            self.none(0x0C);
            self.i16s(0x0D, &[l.layer.0 as i16]);
            self.i16s(0x16, &[l.layer.1 as i16]);
            self.i32s(0x10, &[c(l.x), c(l.y)]);
            self.text(0x19, &l.text);
            self.none(0x11);
        }
        self.none(0x07);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real8_encodes_gds_units() {
        // 1e-3 (user unit in um) and 1e-9 are the classic GDS UNITS values
        assert_eq!(
            real8(1e-3),
            [0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0]
        );
        assert_eq!(real8(1.0), [0x41, 0x10, 0, 0, 0, 0, 0, 0]);
        assert_eq!(real8(0.0), [0; 8]);
    }
}

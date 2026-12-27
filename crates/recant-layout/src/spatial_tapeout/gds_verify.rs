use super::{Bounds, Invalid, Point, Result, Tapeout, Trace, require};
use crate::rules::Layer;
use std::collections::{BTreeMap, BTreeSet};

#[doc = "Inventory read from the complete stream, including headers and end records."]
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GdsStats {
    #[doc = "Number of binary records."]
    pub records: usize,
    #[doc = "Defined structure names, including the top cell."]
    pub cells: BTreeSet<String>,
    #[doc = "Resolved placement of each island."]
    pub instances: BTreeMap<String, (i32, i32)>,
    #[doc = "Number of elements per layer and datatype, including text."]
    pub layers: BTreeMap<Layer, usize>,
    #[doc = "Record count for each link, including its label and keepouts."]
    pub net_records: BTreeMap<String, usize>,
    pub(super) net_layers: BTreeMap<String, BTreeSet<Layer>>,
}

struct Reader<'a> {
    data: &'a [u8],
    stats: GdsStats,
}

fn real(bytes: &[u8]) -> Result<f64> {
    let exponent = i32::from(bytes[0]) - 64;
    let mantissa = u64::from_be_bytes(bytes.try_into().unwrap()) & 0x00ff_ffff_ffff_ffff;
    require(
        exponent < 64 && mantissa >= 1 << 52 && mantissa as f64 as u64 == mantissa,
        "invalid GDS real",
    )?;
    Ok(mantissa as f64 * 2f64.powi(4 * exponent - 56))
}

impl<'a> Reader<'a> {
    fn read(&mut self, kind: u8, data_type: u8) -> Result<&'a [u8]> {
        let [a, b, k, t, ..] = self.data else {
            return Err(Invalid("truncated GDS header".into()));
        };
        let len = usize::from(u16::from_be_bytes([*a, *b]));
        if len < 4
            || !len.is_multiple_of(2)
            || len > self.data.len()
            || (*k, *t) != (kind, data_type)
        {
            return Err(Invalid(format!(
                "bad GDS framing or type at record {}",
                self.stats.records
            )));
        }
        let (record, tail) = self.data.split_at(len);
        self.data = tail;
        self.stats.records += 1;
        Ok(&record[4..])
    }

    fn empty(&mut self, k: u8) -> Result<()> {
        require(self.read(k, 0)?.is_empty(), "unexpected GDS payload")
    }

    fn word(&mut self, k: u8) -> Result<u16> {
        let b = self
            .read(k, 2)?
            .try_into()
            .map_err(|_| Invalid("bad GDS word length".into()))?;
        Ok(u16::from_be_bytes(b))
    }

    fn date(&mut self, k: u8) -> Result<()> {
        let b = self.read(k, 2)?;
        require(
            b.len() == 24
                && b.as_chunks::<12>().0.iter().all(|d| {
                    d.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&word| u16::from_be_bytes(word))
                        .eq([2026, 1, 1, 0, 0, 0])
                }),
            "bad GDS timestamps",
        )
    }

    fn string(&mut self, k: u8) -> Result<&'a str> {
        let raw = self.read(k, 6)?;
        let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
        require(
            !raw.is_empty() && raw.iter().all(u8::is_ascii_graphic),
            "invalid GDS ASCII",
        )?;
        std::str::from_utf8(raw).map_err(|e| Invalid(e.to_string()))
    }

    fn structure(&mut self, expected: &str) -> Result<()> {
        self.date(5)?;
        let name = self.string(6)?;
        require(
            name.len() <= 32 && name == expected && self.stats.cells.insert(name.to_owned()),
            "wrong or duplicate GDS cell",
        )
    }

    fn layer(&mut self, kind: u8, expected: Layer) -> Result<()> {
        let layer = Layer(self.word(13)?, self.word(kind)?);
        require(layer == expected, "wrong GDS layer or datatype")?;
        *self.stats.layers.entry(layer).or_default() += 1;
        Ok(())
    }

    fn xy(&mut self, expected: &[Point]) -> Result<()> {
        let data = self.read(16, 3)?;
        require(data.len() == 8 * expected.len(), "bad GDS XY count")?;
        for (bytes, &p) in data.as_chunks::<8>().0.iter().zip(expected) {
            let [a, b, c, d, e, f, g, h] = *bytes;
            let x = i32::from_be_bytes([a, b, c, d]);
            let y = i32::from_be_bytes([e, f, g, h]);
            require(
                x >= 0 && y >= 0 && (x, y) == p,
                "GDS coordinate mismatch or overflow",
            )?;
        }
        Ok(())
    }

    fn boundary(&mut self, layer: Layer, ((x, y), (u, v)): Bounds) -> Result<()> {
        self.empty(8)?;
        self.layer(14, layer)?;
        require(x < u && y < v, "empty GDS boundary")?;
        self.xy(&[(x, y), (u, y), (u, v), (x, v), (x, y)])?;
        self.empty(17)
    }

    fn path(&mut self, t: &Trace) -> Result<()> {
        self.empty(9)?;
        self.layer(14, t.mask.layer)?;
        let width = i32::from_be_bytes(
            self.read(15, 3)?
                .try_into()
                .map_err(|_| Invalid("bad GDS width".into()))?,
        );
        require(width > 0 && width == t.width, "wrong path width")?;
        self.xy(t.drawn())?;
        self.empty(17)
    }

    fn label(&mut self, layer: Layer, at: Point, text: &str) -> Result<()> {
        self.empty(12)?;
        self.layer(22, layer)?;
        self.xy(&[at])?;
        require(self.string(25)? == text, "wrong GDS label")?;
        self.empty(17)
    }
}

impl Tapeout {
    #[doc = "Read the GDSII package profile and check every element against the placed stack."]
    pub fn verify_gds(&self, bytes: &[u8]) -> Result<GdsStats> {
        let mut r = Reader {
            data: bytes,
            stats: GdsStats::default(),
        };
        require(r.word(0)? == 600, "wrong GDS version")?;
        r.date(1)?;
        require(r.string(2)? == "recant", "wrong library")?;
        let units = r.read(3, 5)?;
        let um = self.grid.rules.dbu.um();
        require(
            units.len() == 16 && real(&units[..8])? == um && real(&units[8..])? == um * 1e-6,
            "wrong GDS units",
        )?;
        for cell in &self.cells {
            let layout = &cell.layout;
            r.structure(&layout.name)?;
            for &(layer, b) in &layout.rects {
                r.boundary(
                    layer,
                    ((b.x0 as i32, b.y0 as i32), (b.x1 as i32, b.y1 as i32)),
                )?;
            }
            for l in &layout.labels {
                r.label(l.layer, (l.x as i32, l.y as i32), &l.text)?;
            }
            r.empty(7)?;
        }
        r.structure(&self.id)?;
        r.boundary(self.grid.rules.layers.boundary, ((0, 0), self.grid.size))?;
        for cell in &self.cells {
            r.empty(10)?;
            let target = r.string(18)?;
            require(
                r.stats.cells.contains(target) && target != self.id,
                "dangling or recursive SREF",
            )?;
            require(
                target == cell.layout.name
                    && r.stats
                        .instances
                        .insert(target.into(), cell.origin)
                        .is_none(),
                "wrong GDS instance",
            )?;
            r.xy(&[cell.origin])?;
            r.empty(17)?;
            r.boundary(cell.guard.0.layer, cell.guard.1)?;
        }
        for n in &self.nets {
            let start = r.stats.records;
            let before = r.stats.layers.clone();
            let route = &n.route;
            r.label(n.label.layer, n.start, &n.name)?;
            for trace in route.traces.iter().chain(&route.rings) {
                r.path(trace)?;
            }
            for &(layer, b) in route.cuts.iter().chain(&route.keepouts) {
                r.boundary(layer.layer, b)?;
            }
            r.stats
                .net_records
                .insert(n.name.clone(), r.stats.records - start);
            let changed = r
                .stats
                .layers
                .iter()
                .filter_map(|(k, v)| (before.get(k) != Some(v)).then_some(*k))
                .collect();
            r.stats.net_layers.insert(n.name.clone(), changed);
        }
        r.empty(7)?;
        r.empty(4)?;
        require(r.data.is_empty(), "trailing data after ENDLIB")?;
        Ok(r.stats)
    }
}

use super::{Bounds, Mask, Point, Tapeout, Trace};
use crate::gds::Stream;

fn layer(s: &mut Stream, mask: Mask, kind: u8) {
    let layer = mask.layer;
    s.i16s(0x0d, &[layer.0 as i16]);
    s.i16s(kind, &[layer.1 as i16]);
}

fn boundary(s: &mut Stream, mask: Mask, ((x, y), (u, v)): Bounds) {
    s.none(0x08);
    layer(s, mask, 0x0e);
    s.i32s(0x10, &[x, y, u, y, u, v, x, v, x, y]);
    s.none(0x11);
}

fn path(s: &mut Stream, trace: &Trace) {
    s.none(0x09);
    layer(s, trace.mask, 0x0e);
    s.i32s(0x0f, &[trace.width]);
    let xy = trace
        .drawn()
        .iter()
        .flat_map(|&(x, y)| [x, y])
        .collect::<Vec<_>>();
    s.i32s(0x10, &xy);
    s.none(0x11);
}

fn label(s: &mut Stream, mask: Mask, (x, y): Point, name: &str) {
    s.none(0x0c);
    layer(s, mask, 0x16);
    s.i32s(0x10, &[x, y]);
    s.text(0x19, name);
    s.none(0x11);
}

impl Tapeout {
    #[doc = "Binary GDSII with one structure per placed clock domain and a single top cell."]
    pub fn gds(&self) -> Vec<u8> {
        let mut s = Stream::library(self.grid.rules.dbu);
        for cell in &self.cells {
            s.layout(&cell.layout);
        }
        s.structure(&self.id);
        boundary(&mut s, self.grid.mask("DIE", 0), ((0, 0), self.grid.size));
        for cell in &self.cells {
            s.none(0x0a);
            s.text(0x12, &cell.layout.name);
            s.i32s(0x10, &[cell.origin.0, cell.origin.1]);
            s.none(0x11);
            boundary(&mut s, cell.guard.0, cell.guard.1);
        }
        for net in &self.nets {
            let r = &net.route;
            label(&mut s, net.label, net.start, &net.name);
            for trace in r.traces.iter().chain(&r.rings) {
                path(&mut s, trace);
            }
            for &(mask, rect) in r.cuts.iter().chain(&r.keepouts) {
                boundary(&mut s, mask, rect);
            }
        }
        s.none(0x07);
        s.finish()
    }
}

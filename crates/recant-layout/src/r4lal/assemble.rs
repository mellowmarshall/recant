#![doc = "Top-level hierarchical GDSII assembly around a routed core."]

use std::collections::BTreeSet;

use crate::gds::{CellRef, GdsCell, HierarchicalGds, write_hierarchical};
use crate::r4lal::core::Core;
use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::htree::{Frame, Plate, ballast_rows, draw_tree};
use crate::r4lal::library::CellLibrary;
use crate::r4lal::maze_draw::draw;
use crate::r4lal::place::{Inst, PinRef};
use crate::r4lal::rc::Attach;
use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::{Label, Layout, Rect};

const LEFT: i64 = 9;
const RING: i64 = 2;
const STRAP: i64 = 6;
const TOP_MARGIN: i64 = 3;

pub(crate) struct Top {
    pub(crate) name: String,
    pub(crate) gds: Vec<u8>,
    pub(crate) wiring: GdsStruct,
    pub(crate) attaches: Vec<Attach>,
    pub(crate) plates: Vec<Plate>,
    pub(crate) width_um: f64,
    pub(crate) height_um: f64,
    dy: i64,
}

impl Top {
    pub(crate) fn origin(&self, core: &Core, inst: &Inst, t: &Tech) -> (i64, i64) {
        let row = core.row_base[inst.row] + self.dy;
        ((inst.col + LEFT) * t.pitch, row * t.pitch)
    }
}

struct Canvas<'a> {
    t: &'a Tech,
    f: Frame,
    rects: Vec<(Layer, Rect)>,
    labels: Vec<Label>,
}

impl Canvas<'_> {
    fn row_bar(&mut self, l: usize, c0: i64, c1: i64, row: i64) {
        self.rects
            .push((self.t.metal(l), self.t.wire((c0, row), (c1, row))));
    }

    fn supply_stack(&mut self, col: i64, row: i64, top: usize) {
        for l in 0..top {
            for c in col - 1..=col + 1 {
                self.rects.push((self.t.via(l), self.t.via_rect(c, row)));
            }
            if l + 1 < 4 {
                self.row_bar(l + 1, col - 1, col + 1, row);
            }
        }
    }

    fn supplies(&mut self, core: &Core) {
        let right = LEFT + core.placed.cols + 2;
        for r in &core.vss_rows {
            let row = r + self.f.dy;
            let (a, b) = (self.f.ring_left, self.f.ring_right);
            self.row_bar(0, a - 1, b + 1, row);
            self.supply_stack(a, row, 4);
            self.supply_stack(b, row, 4);
        }
        for r in &core.vdd_rows {
            let row = r + self.f.dy;
            self.row_bar(0, STRAP - 1, right + 1, row);
            self.supply_stack(STRAP, row, 3);
            self.supply_stack(right, row, 3);
        }
        if let (Some(a), Some(b)) = (core.vdd_rows.first(), core.vdd_rows.last()) {
            for c in [STRAP, right] {
                let strap = self.t.wire((c - 1, a + self.f.dy), (c + 1, b + self.f.dy));
                self.rects.push((self.t.metal(3), strap));
            }
            self.label(3, self.t.at(STRAP), self.t.at(a + self.f.dy), "vdd");
        }
        let (x, y) = (self.t.at(RING), self.t.at(RING));
        self.label(4, x, y, "vss");
    }

    fn label(&mut self, l: usize, x: i64, y: i64, text: &str) {
        self.labels.push(Label {
            layer: self.t.pin_layer(l),
            x,
            y,
            text: text.to_string(),
        });
    }
}

fn shift(r: &Rect, dx: i64, dy: i64) -> Rect {
    Rect::new(r.x0 + dx, r.y0 + dy, r.x1 + dx, r.y1 + dy)
}

fn row_fill(c: &mut Canvas<'_>, core: &Core, lib: &CellLibrary) {
    let p = c.t.pitch;
    let (x0, x1) = (LEFT * p, (LEFT + core.placed.cols) * p);
    let nwell = c.t.rules.layers.nwell;
    for (k, row) in core.placed.rows.iter().enumerate() {
        let shapes = &lib.cells[&core.placed.insts[row[0]].role].shapes;
        let y = (core.row_base[k] + c.f.dy) * p;
        for (_, r) in shapes.rects.iter().filter(|(l, _)| *l == nwell) {
            c.rects.push((nwell, Rect::new(x0, r.y0 + y, x1, r.y1 + y)));
        }
    }
    for t in &core.trunks {
        let y = c.t.at(t.row + c.f.dy);
        let half = c.t.wire_half;
        c.rects
            .push((c.t.metal(2), Rect::new(x0, y - half, x1, y + half)));
    }
}

#[doc = "Assemble the full hierarchical macro with `ballast_f` farads of MIM ballast per phase, labelling every routed wire outside `ports` with its name from `names`."]
pub(crate) fn assemble(
    name: &str,
    core: &Core,
    lib: &CellLibrary,
    names: &[String],
    ports: &BTreeSet<usize>,
    ballast_f: [f64; 4],
) -> Result<Top, String> {
    let t = &lib.tech;
    let dy = ballast_rows(t, ballast_f)?;
    let f = Frame {
        dx: LEFT,
        dy,
        ring_left: RING,
        ring_right: LEFT + core.placed.cols + STRAP,
        ring_low: RING,
        ring_high: dy + core.rows + TOP_MARGIN,
    };
    let (cols, rows) = (f.ring_right + 3, f.ring_high + 3);
    let (rects, plates) = draw_tree(t, &core.tree, &core.trunks, &f, ballast_f)?;
    let mut c = Canvas {
        t,
        rects,
        f,
        labels: Vec::new(),
    };
    c.supplies(core);
    row_fill(&mut c, core, lib);
    for (p, w) in core.placed.pieces.iter().zip(&core.wiring) {
        let ends = [core.pin_node(lib, &p.from)?, core.pin_node(lib, &p.to)?];
        draw(t, w, &ends, LEFT, dy, &mut c.rects);
        let stub = |e: &PinRef| core.placed.insts[e.inst].port_base.is_some();
        if !ports.contains(&p.wire) && !stub(&p.from) && !stub(&p.to) {
            let (x, y) = (i64::from(ends[0].x) + LEFT, i64::from(ends[0].y) + dy);
            let text = format!("{}_{}", names[p.wire], if p.high { "h" } else { "l" });
            c.label(ends[0].l.into(), t.at(x), t.at(y), &text);
        }
    }
    let mut refs = Vec::new();
    let mut attaches = Vec::new();
    let mut stubs = Vec::new();
    for (i, inst) in core.placed.insts.iter().enumerate() {
        let cell = &lib.cells[&inst.role];
        let (x, y) = (
            (inst.col + LEFT) * t.pitch,
            (core.row_base[inst.row] + dy) * t.pitch,
        );
        refs.push(CellRef {
            cell: cell.name.clone(),
            x,
            y,
            reflect_x: false,
            angle_deg: 0.0,
        });
        if let Some(base) = &inst.port_base {
            let moved = cell.shapes.rects.iter();
            stubs.extend(moved.map(|(l, r)| (*l, shift(r, x, y))));
            for (port, tag) in [("d_h", "h"), ("d_l", "l")] {
                let pin = cell.pins[port].iter().max_by_key(|p| p.l);
                let pin = pin.ok_or("boundary stub has no landing pad")?;
                let at = Rect::new(
                    pin.rect.x0 + x,
                    pin.rect.y0 + y,
                    pin.rect.x1 + x,
                    pin.rect.y1 + y,
                );
                let text = format!("{base}_{tag}");
                c.label(pin.l, (at.x0 + at.x1) / 2, (at.y0 + at.y1) / 2, &text);
                attaches.push(Attach {
                    inst: None,
                    port: text,
                    l: pin.l,
                    rect: at,
                });
            }
            continue;
        }
        for (port, pins) in &cell.pins {
            for pin in pins.iter().filter(|_| port != "vdd" && port != "vss") {
                attaches.push(Attach {
                    inst: Some(i),
                    port: port.clone(),
                    l: pin.l,
                    rect: shift(&pin.rect, x, y),
                });
            }
        }
    }
    for p in 0..4 {
        let y = t.at(core.tree.mid + dy + 6 * p as i64 - 9);
        let [a, b] = core.tree.spines;
        let x = (t.at(a + LEFT) + t.at(b + LEFT)) / 2 + (6 * p as i64 - 9) * t.pitch;
        c.label(4, x, y, &format!("p{p}"));
        attaches.push(Attach {
            inst: None,
            port: format!("p{p}"),
            l: 4,
            rect: Rect::new(x, y, x, y),
        });
    }
    let (width, height) = (cols * t.pitch, rows * t.pitch);
    let outline = Rect::new(0, 0, width, height);
    c.rects.push((t.rules.layers.boundary, outline));
    let mut wiring = GdsStruct {
        rects: c.rects.clone(),
        labels: Vec::new(),
        refs: Vec::new(),
    };
    wiring.rects.extend(stubs);
    let top = GdsCell {
        layout: Layout {
            name: name.to_string(),
            rects: c.rects,
            labels: c.labels,
            width,
            height,
        },
        refs,
    };
    let mut cells = lib.gds_cells(core.placed.insts.iter().map(|i| i.role.as_str()));
    cells.push(top);
    let hier = HierarchicalGds {
        top: name.to_string(),
        cells,
    };
    Ok(Top {
        name: name.to_string(),
        gds: write_hierarchical(&hier, t.rules.dbu)?,
        wiring,
        attaches,
        plates,
        width_um: t.rules.um(width),
        height_um: t.rules.um(height),
        dy,
    })
}

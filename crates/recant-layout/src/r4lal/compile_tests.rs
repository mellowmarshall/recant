use recant_netlist::r4lal_spice::emit_r4lal_spice;

use super::*;
use crate::gds::{CellRef, GdsCell, HierarchicalGds, write_hierarchical};
use crate::r4lal::gds_in::{GdsFile, GdsStruct, read_gds};
use crate::rules::Layer;
use crate::shapes::{Layout, Rect};

const MAJ: &str = include_str!("../../../recant-netlist/kernels/cuccaro_maj.rc");

fn rewrite(file: &GdsFile, top: &str, lib: &CellLibrary) -> Vec<u8> {
    let cells = file
        .cells
        .iter()
        .map(|(name, c)| GdsCell {
            layout: Layout {
                name: name.clone(),
                rects: c.rects.clone(),
                labels: c.labels.clone(),
                ..Layout::default()
            },
            refs: c
                .refs
                .iter()
                .map(|r| CellRef {
                    cell: r.cell.clone(),
                    x: r.x,
                    y: r.y,
                    reflect_x: r.mirror,
                    angle_deg: 90.0 * f64::from(r.quarter_turns),
                })
                .collect(),
        })
        .collect();
    let hier = HierarchicalGds {
        top: top.into(),
        cells,
    };
    write_hierarchical(&hier, lib.tech.rules.dbu).unwrap()
}

struct Case {
    net: R4lalNetlist,
    routed: Routed<'static>,
    schematic: String,
}

impl Case {
    fn new() -> Self {
        let lib = CellLibrary::builtin().unwrap();
        let (_, net) = lower_rc_source_r4lal("cuccaro_maj", MAJ, 1, &[]).unwrap();
        let setup = SignoffSetup::analytical();
        let routed = implement(&net, "cuccaro_maj", lib, &setup).unwrap();
        let schematic = emit_r4lal_spice(&net, "cuccaro_maj");
        Self {
            net,
            routed,
            schematic,
        }
    }

    fn check(&self, edit: impl FnOnce(&mut Vec<(Layer, Rect)>)) -> PhysicalCheck {
        self.check_cell(|c| edit(&mut c.rects))
    }

    fn check_cell(&self, edit: impl FnOnce(&mut GdsStruct)) -> PhysicalCheck {
        let lib = self.routed.lib;
        let mut file = read_gds(&self.routed.top.gds, lib.tech.rules.dbu).unwrap();
        edit(file.cells.get_mut("cuccaro_maj").unwrap());
        let gds = rewrite(&file, "cuccaro_maj", lib);
        self.routed
            .check(&self.net, &gds, &self.schematic)
            .unwrap()
            .report
    }
}

#[test]
fn damaged_polygons_are_reported_as_opens_shorts_and_drc_errors() {
    let case = Case::new();
    let t = &case.routed.lib.tech;
    assert!(case.check(|_| {}).is_clean());

    let wire = case.routed.core.wiring[4].edges.clone();
    let ends = &case.routed.core.placed.pieces[4];
    let node = case
        .routed
        .core
        .pin_node(case.routed.lib, &ends.from)
        .unwrap();
    assert!(wire.iter().any(|e| e.0 == node || e.1 == node));
    let origin = case.routed.top.origin(
        &case.routed.core,
        &case.routed.core.placed.insts[ends.from.inst],
        t,
    );
    let inst = &case.routed.core.placed.insts[ends.from.inst];
    let row = case.routed.core.row_base[inst.row];
    let x = origin.0 + t.at(i64::from(node.x) - inst.col);
    let y = origin.1 + t.at(i64::from(node.y) - row);
    let pad = Rect::square(x, y, 2 * t.wire_half);

    let cut = case.check(|rects| {
        rects.retain(|(l, r)| !(*l == t.metal(1) && r.touches(&pad)));
    });
    assert!(
        cut.opens > 0 && cut.lvs_error.is_some(),
        "{}",
        cut.summary()
    );

    let bridge = Rect::new(pad.x0 - 6 * t.pitch, pad.y0, pad.x1 + 6 * t.pitch, pad.y1);
    let short = case.check(|rects| rects.push((t.metal(1), bridge)));
    assert!(
        short.shorts > 0 && short.lvs_error.is_some(),
        "{}",
        short.summary()
    );

    let sliver = Rect::new(pad.x1 + 10, pad.y0, pad.x1 + 86, pad.y1);
    let close = case.check(|rects| rects.push((t.metal(1), sliver)));
    assert!(
        close.drc.iter().any(|v| v.rule == "GF180.M2"),
        "{}",
        close.summary()
    );

    let tree = case.check(|rects| rects.retain(|(l, _)| *l != t.via(3)));
    assert!(tree.opens > 0 && !tree.is_clean(), "{}", tree.summary());
}

#[test]
fn ballast_markers_plates_and_wire_labels_are_checked() {
    let case = Case::new();
    let t = &case.routed.lib.tech;
    let y = &t.rules.layers;
    for marker in [y.cap_mk, y.mim_l_mk] {
        let bare = case.check(|rects| rects.retain(|(l, _)| *l != marker));
        assert!(!bare.issues.is_empty(), "{}", bare.summary());
    }
    let lost = case.check(|rects| {
        let k = rects.iter().position(|(l, _)| *l == y.fusetop).unwrap();
        rects.remove(k);
    });
    assert!(lost.issues.iter().any(|i| i.contains("MIM ballast")));

    let mislabelled = case.check_cell(|c| {
        let inner: Vec<usize> = (0..c.labels.len())
            .filter(|&k| c.labels[k].text.starts_with("w_"))
            .collect();
        assert_eq!(inner.len(), 16);
        let (a, b) = (inner[0], inner[1]);
        let text = c.labels[a].text.clone();
        c.labels[a].text = std::mem::replace(&mut c.labels[b].text, text);
    });
    assert_eq!(mislabelled.lvs_error, None);
    assert_eq!(
        mislabelled
            .issues
            .iter()
            .filter(|i| i.starts_with("label"))
            .count(),
        2
    );
}

#[test]
fn clock_tree_rc_scales_with_the_polygons_and_ballast_equalizes_phases() {
    let case = Case::new();
    let caps = SignoffSetup::analytical()
        .run(&case.net, &network(&case.routed.clock, &case.routed.nets))
        .unwrap()
        .balance
        .nominal_cap_f;
    assert!(spread(&caps) < BALANCE_GOAL, "{caps:?}");
    let t = &case.routed.lib.tech;
    let mut narrow = case.routed.top.wiring.clone();
    for (_, r) in narrow.rects.iter_mut().filter(|(l, _)| *l == t.metal(4)) {
        if r.w() == t.rules.htree_m5_w && r.h() > r.w() {
            (r.x0, r.x1) = (r.x0 + 100, r.x1 - 100);
        }
    }
    let mesh = meshes(t, &narrow, &case.routed.top.attaches);
    let (thin, _) = reduce(&case.routed.top.attaches, &mesh, &case.routed.wires).unwrap();
    for (a, b) in case.routed.clock.iter().zip(&thin) {
        assert!(b.r_tree_ohm > 1.2 * a.r_tree_ohm, "{a:?} {b:?}");
    }
}

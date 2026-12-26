//! Symmetric multi-phase `M4`/`M5`/`V4` H-tree clock router.

use std::collections::BTreeSet;

use super::geom::{DerivedGeom, axis_center, derive_geom};
use super::{ClockTreeError, ClockTreeSpec};
use crate::rules::{Layer, Rules};
use crate::shapes::{Label, Layout, Rect};

pub use super::drc::check_clock_tree_drc;
pub use super::geom::{ClockEdge, ClockLeaf, ClockMetal, PhaseClockTree, RoutedClockTree};

#[derive(Clone, Copy)]
struct SplitCursor {
    node_id: usize,
    pos: (i64, i64),
    last_metal: ClockMetal,
    r0: usize,
    r1: usize,
    c0: usize,
    c1: usize,
    h_step: usize,
    v_step: usize,
}

struct SkeletonBuilder {
    g: DerivedGeom,
    leaf_cap_f: f64,
    node_count: usize,
    m4_rects: Vec<Rect>,
    m5_rects: Vec<Rect>,
    v4_centers: BTreeSet<(i64, i64)>,
    edges: Vec<ClockEdge>,
    leaves: Vec<ClockLeaf>,
}

impl SkeletonBuilder {
    fn new(g: DerivedGeom, leaf_cap_f: f64) -> Self {
        Self {
            g,
            leaf_cap_f,
            node_count: 0,
            m4_rects: Vec::new(),
            m5_rects: Vec::new(),
            v4_centers: BTreeSet::new(),
            edges: Vec::new(),
            leaves: Vec::new(),
        }
    }

    fn alloc_node(&mut self) -> usize {
        let id = self.node_count;
        self.node_count += 1;
        id
    }

    fn center_x(&self, c0: usize, c1: usize, v_step: usize) -> i64 {
        axis_center(
            c0,
            c1,
            self.g.cols,
            self.g.tile_w_du,
            self.g.extra_v,
            v_step,
        )
    }

    fn center_y(&self, r0: usize, r1: usize, h_step: usize) -> i64 {
        axis_center(
            r0,
            r1,
            self.g.rows,
            self.g.tile_h_du,
            self.g.extra_h,
            h_step,
        )
    }

    fn emit_m4_bar(&mut self, x0: i64, x1: i64, cy: i64) {
        self.m4_rects.push(Rect::new(
            x0 - self.g.v4_m4_reach_du,
            cy - self.g.w_m4_du / 2,
            x1 + self.g.v4_m4_reach_du,
            cy + self.g.w_m4_du / 2,
        ));
    }

    fn emit_m5_bar(&mut self, cx: i64, y0: i64, y1: i64) {
        self.m5_rects.push(Rect::new(
            cx - self.g.w_m5_du / 2,
            y0 - self.g.v4_m5_reach_du,
            cx + self.g.w_m5_du / 2,
            y1 + self.g.v4_m5_reach_du,
        ));
    }

    fn add_edge(
        &mut self,
        parent: usize,
        child: usize,
        metal: ClockMetal,
        start_du: (i64, i64),
        end_du: (i64, i64),
        downstream_via: bool,
    ) {
        let length_du = (end_du.0 - start_du.0).abs() + (end_du.1 - start_du.1).abs();
        let width_du = match metal {
            ClockMetal::M4 => self.g.w_m4_du,
            ClockMetal::M5 => self.g.w_m5_du,
        };
        self.edges.push(ClockEdge {
            parent,
            child,
            metal,
            start_du,
            end_du,
            length_du,
            width_du,
            downstream_via,
        });
    }

    fn split_recursive(&mut self, cur: SplitCursor) {
        let nr = cur.r1 - cur.r0;
        let nc = cur.c1 - cur.c0;
        if nr == 1 && nc == 1 {
            self.leaves.push(ClockLeaf {
                node_id: cur.node_id,
                row: cur.r0,
                col: cur.c0,
                pos_du: cur.pos,
                cap_f: self.leaf_cap_f,
            });
            return;
        }
        let split_horiz = if nc != nr {
            nc > nr
        } else {
            cur.last_metal == ClockMetal::M5
        };

        let (mut node, mut pos, mut hs, mut vs) = (cur.node_id, cur.pos, cur.h_step, cur.v_step);
        if split_horiz && cur.last_metal == ClockMetal::M4 {
            let ny = self.center_y(cur.r0, cur.r1, hs + 1);
            let jog = self.alloc_node();
            self.emit_m5_bar(pos.0, pos.1.min(ny), pos.1.max(ny));
            self.v4_centers.insert(pos);
            self.v4_centers.insert((pos.0, ny));
            self.add_edge(node, jog, ClockMetal::M5, pos, (pos.0, ny), true);
            (node, pos, hs) = (jog, (pos.0, ny), hs + 1);
        } else if !split_horiz && cur.last_metal == ClockMetal::M5 {
            let nx = self.center_x(cur.c0, cur.c1, vs + 1);
            let jog = self.alloc_node();
            self.emit_m4_bar(pos.0.min(nx), pos.0.max(nx), pos.1);
            self.v4_centers.insert(pos);
            self.v4_centers.insert((nx, pos.1));
            self.add_edge(node, jog, ClockMetal::M4, pos, (nx, pos.1), true);
            (node, pos, vs) = (jog, (nx, pos.1), vs + 1);
        }

        if split_horiz {
            let mid = (cur.c0 + cur.c1) / 2;
            let xl = self.center_x(cur.c0, mid, vs);
            let xr = self.center_x(mid, cur.c1, vs);
            let cy = pos.1;
            self.emit_m4_bar(xl, xr, cy);
            let more = nr > 1 || (mid - cur.c0) > 1;
            let (lid, rid) = (self.alloc_node(), self.alloc_node());
            if more {
                self.v4_centers.insert((xl, cy));
                self.v4_centers.insert((xr, cy));
            }
            self.add_edge(node, lid, ClockMetal::M4, pos, (xl, cy), more);
            self.add_edge(node, rid, ClockMetal::M4, pos, (xr, cy), more);
            self.split_recursive(SplitCursor {
                node_id: lid,
                pos: (xl, cy),
                last_metal: ClockMetal::M4,
                r0: cur.r0,
                r1: cur.r1,
                c0: cur.c0,
                c1: mid,
                h_step: hs,
                v_step: vs,
            });
            self.split_recursive(SplitCursor {
                node_id: rid,
                pos: (xr, cy),
                last_metal: ClockMetal::M4,
                r0: cur.r0,
                r1: cur.r1,
                c0: mid,
                c1: cur.c1,
                h_step: hs,
                v_step: vs,
            });
        } else {
            let mid = (cur.r0 + cur.r1) / 2;
            let yb = self.center_y(cur.r0, mid, hs);
            let yt = self.center_y(mid, cur.r1, hs);
            let cx = pos.0;
            self.emit_m5_bar(cx, yb, yt);
            let more = nc > 1 || (mid - cur.r0) > 1;
            let (bid, tid) = (self.alloc_node(), self.alloc_node());
            if more {
                self.v4_centers.insert((cx, yb));
                self.v4_centers.insert((cx, yt));
            }
            self.add_edge(node, bid, ClockMetal::M5, pos, (cx, yb), more);
            self.add_edge(node, tid, ClockMetal::M5, pos, (cx, yt), more);
            self.split_recursive(SplitCursor {
                node_id: bid,
                pos: (cx, yb),
                last_metal: ClockMetal::M5,
                r0: cur.r0,
                r1: mid,
                c0: cur.c0,
                c1: cur.c1,
                h_step: hs,
                v_step: vs,
            });
            self.split_recursive(SplitCursor {
                node_id: tid,
                pos: (cx, yt),
                last_metal: ClockMetal::M5,
                r0: mid,
                r1: cur.r1,
                c0: cur.c0,
                c1: cur.c1,
                h_step: hs,
                v_step: vs,
            });
        }
    }
}

fn translate_rect(r: &Rect, dx: i64, dy: i64) -> Rect {
    Rect::new(r.x0 + dx, r.y0 + dy, r.x1 + dx, r.y1 + dy)
}

/// Synthesize a deterministic, symmetric, multi-phase H-tree clock network.
pub fn route_clock_tree(
    spec: &ClockTreeSpec,
    r: &Rules,
) -> Result<RoutedClockTree, ClockTreeError> {
    spec.validate(r)?;
    let g = derive_geom(spec, r)?;
    let mut skel = SkeletonBuilder::new(g, spec.leaf_cap_f);
    let root_x = skel.center_x(0, spec.cols, 0);
    let root_y = skel.center_y(0, spec.rows, 0);
    let root_pos = (root_x, root_y);

    let root_port = skel.alloc_node();
    let root_trunk = skel.alloc_node();
    skel.v4_centers.insert(root_pos);
    let first_horiz = spec.cols >= spec.rows;
    if spec.rows == 1 && spec.cols == 1 {
        skel.m5_rects.push(Rect::square(root_x, root_y, g.w_m5_du));
        skel.m4_rects.push(Rect::new(
            root_x - g.m4_pad_half_du,
            root_y - g.w_m4_du / 2,
            root_x + g.m4_pad_half_du,
            root_y + g.w_m4_du / 2,
        ));
        skel.add_edge(
            root_port,
            root_trunk,
            ClockMetal::M4,
            (root_x - g.m4_pad_half_du, root_y),
            root_pos,
            true,
        );
        skel.leaves.push(ClockLeaf {
            node_id: root_trunk,
            row: 0,
            col: 0,
            pos_du: root_pos,
            cap_f: spec.leaf_cap_f,
        });
    } else {
        let root_metal = if first_horiz {
            skel.m5_rects.push(Rect::square(root_x, root_y, g.w_m5_du));
            ClockMetal::M5
        } else {
            skel.m4_rects.push(Rect::new(
                root_x - g.m4_pad_half_du,
                root_y - g.w_m4_du / 2,
                root_x + g.m4_pad_half_du,
                root_y + g.w_m4_du / 2,
            ));
            ClockMetal::M4
        };
        skel.add_edge(root_port, root_trunk, root_metal, root_pos, root_pos, true);
        skel.split_recursive(SplitCursor {
            node_id: root_trunk,
            pos: root_pos,
            last_metal: root_metal,
            r0: 0,
            r1: spec.rows,
            c0: 0,
            c1: spec.cols,
            h_step: 0,
            v_step: 0,
        });
    }

    skel.leaves.sort_by_key(|leaf| (leaf.row, leaf.col));
    let v4_base: Vec<Rect> = skel
        .v4_centers
        .iter()
        .map(|&(vx, vy)| Rect::square(vx, vy, g.v4_w_du))
        .collect();

    let l = &r.layers;
    let p_names = spec.family.phase_names();
    let p_cnt = p_names.len() as i64;
    let mut phases = Vec::with_capacity(p_names.len());
    let mut rects: Vec<(Layer, Rect)> =
        vec![(l.boundary, Rect::new(0, 0, g.width_du, g.height_du))];
    let mut labels: Vec<Label> = Vec::new();

    for (idx, &phase_name) in p_names.iter().enumerate() {
        let dx = (2 * idx as i64 - (p_cnt - 1)) * (g.step_x_du / 2);
        let dy = (2 * idx as i64 - (p_cnt - 1)) * (g.step_y_du / 2);
        let m4_rects: Vec<Rect> = skel
            .m4_rects
            .iter()
            .map(|rc| translate_rect(rc, dx, dy))
            .collect();
        let m5_rects: Vec<Rect> = skel
            .m5_rects
            .iter()
            .map(|rc| translate_rect(rc, dx, dy))
            .collect();
        let v4_rects: Vec<Rect> = v4_base
            .iter()
            .map(|rc| translate_rect(rc, dx, dy))
            .collect();
        let edges: Vec<ClockEdge> = skel
            .edges
            .iter()
            .map(|e| ClockEdge {
                start_du: (e.start_du.0 + dx, e.start_du.1 + dy),
                end_du: (e.end_du.0 + dx, e.end_du.1 + dy),
                ..*e
            })
            .collect();
        let leaves: Vec<ClockLeaf> = skel
            .leaves
            .iter()
            .map(|leaf| ClockLeaf {
                pos_du: (leaf.pos_du.0 + dx, leaf.pos_du.1 + dy),
                ..*leaf
            })
            .collect();
        let phase_root = (root_x + dx, root_y + dy);

        rects.extend(m4_rects.iter().map(|&rc| (l.m4, rc)));
        rects.extend(m5_rects.iter().map(|&rc| (l.m5, rc)));
        rects.extend(v4_rects.iter().map(|&rc| (l.v4, rc)));
        labels.push(Label {
            layer: if first_horiz { l.m5_pin } else { l.m4_pin },
            x: phase_root.0,
            y: phase_root.1,
            text: phase_name.to_string(),
        });
        phases.push(PhaseClockTree {
            phase_index: idx,
            name: phase_name.to_string(),
            root_du: phase_root,
            node_count: skel.node_count,
            m4_rects,
            m5_rects,
            v4_rects,
            edges,
            leaves,
        });
    }

    let layout = Layout {
        name: spec.name.clone(),
        rects,
        labels,
        width: g.width_du,
        height: g.height_du,
    };

    Ok(RoutedClockTree {
        name: spec.name.clone(),
        family: spec.family,
        rows: spec.rows,
        cols: spec.cols,
        width_du: g.width_du,
        height_du: g.height_du,
        tile_width_du: g.tile_w_du,
        tile_height_du: g.tile_h_du,
        track_pitch_x_du: g.step_x_du,
        track_pitch_y_du: g.step_y_du,
        phases,
        layout,
    })
}

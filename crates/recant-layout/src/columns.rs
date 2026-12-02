//! The columns of a slice (issues #1083, #1089): one per level, left to
//! right, each as wide as the widest stage cell of its level (the
//! Toffoli's: the AND's 24 CPP, then the XOR's 48, flipped; the adder's
//! levels mix buffers, ANDs, XORs and muxes). The bit rows stack them
//! bottom to top, one cell height apart. A cell narrower than its column,
//! and a row's empty place in a column, leave a gap the slice fills
//! ([`Columns::gaps`], [`crate::filler`]). An irregular slice's columns
//! stand a spacer apart, filled too: two cells whose M2 and V2 run to
//! their edges (an XOR beside an XOR) do not abut.

use recant_spice::lal2_chain::Op;

use crate::Generated;
use crate::slice_stage::Stage;

/// The slice's columns.
#[derive(Debug, Clone)]
pub struct Columns {
    /// The placed stage cell of each function, in the order of the first
    /// stage that places it (by level, then bit row).
    pub cells: Vec<(Op, Generated)>,
    /// Each level's left x, from level 1, then the right end of the last.
    pub x: Vec<i64>,
}

/// A gap of a column: its level, bit row, left x, width, and the cell
/// whose template it continues (its own row's stage's, or the column's
/// widest).
#[derive(Debug, Clone, Copy)]
pub struct Gap<'a> {
    /// The level.
    pub level: usize,
    /// The bit row.
    pub bit: usize,
    /// The left x.
    pub x: i64,
    /// The width.
    pub w: i64,
    /// The cell it continues.
    pub cell: &'a Generated,
}

impl Columns {
    /// The columns of `stages`, each function's cell from `cell`, `space`
    /// apart.
    pub fn new(
        stages: &[Stage],
        space: i64,
        cell: &dyn Fn(Op) -> Result<Generated, String>,
    ) -> Result<Columns, String> {
        let top = stages.iter().map(|s| s.level).max().unwrap_or(0);
        let mut by_level: Vec<&Stage> = stages.iter().collect();
        by_level.sort_by_key(|s| (s.level, s.bit));
        let mut cells: Vec<(Op, Generated)> = Vec::new();
        for st in by_level {
            if !cells.iter().any(|(o, _)| *o == st.op) {
                cells.push((st.op, cell(st.op)?));
            }
        }
        let h = cells.first().map_or(0, |c| c.1.layout.height);
        if let Some((o, c)) = cells.iter().find(|c| c.1.layout.height != h) {
            return Err(format!(
                "Op::{o:?} cell {} tall, not {h}: the columns share one row height",
                c.layout.height
            ));
        }
        let mut c = Columns { cells, x: vec![0] };
        for k in 1..=top {
            let w = (stages.iter().filter(|s| s.level == k))
                .map(|s| c.cell(s.op).layout.width)
                .max()
                .unwrap_or(0);
            c.x.push(c.x[k - 1] + w + if k < top { space } else { 0 });
        }
        Ok(c)
    }

    /// The placed cell of `op`.
    pub fn cell(&self, op: Op) -> &Generated {
        let found = self.cells.iter().find(|(o, _)| *o == op);
        &found.unwrap_or_else(|| panic!("no Op::{op:?} cell")).1
    }

    /// The levels.
    pub fn levels(&self) -> usize {
        self.x.len() - 1
    }

    pub(crate) fn widen(&mut self, space: i64) {
        let gaps = self.levels().saturating_sub(1);
        for (k, x) in self.x.iter_mut().enumerate() {
            *x += k.min(gaps) as i64 * space;
        }
    }

    /// The origin of stage `st`'s cell: its level's column and its bit's
    /// row.
    pub fn origin(&self, st: &Stage) -> (i64, i64) {
        (self.x[st.level - 1], st.bit as i64 * self.height())
    }

    /// The cells' total width.
    pub fn width(&self) -> i64 {
        self.x.last().copied().unwrap_or(0)
    }

    /// The row height.
    pub fn height(&self) -> i64 {
        self.cells.first().map_or(0, |c| c.1.layout.height)
    }

    /// The level whose column holds `x` (as `um` gives the x of a dbu
    /// value).
    pub fn level_at(&self, x: f64, um: &dyn Fn(i64) -> f64) -> Option<usize> {
        (1..self.x.len()).find(|k| um(self.x[k - 1]) <= x && x < um(self.x[*k]))
    }

    /// The gaps of `stages` in `bits` rows: right of each cell narrower
    /// than its column, and each empty place (module notes).
    pub fn gaps(&self, stages: &[Stage], bits: usize) -> Vec<Gap<'_>> {
        let mut out = Vec::new();
        for k in 1..=self.levels() {
            let (x0, x1) = (self.x[k - 1], self.x[k]);
            let here: Vec<&Stage> = stages.iter().filter(|s| s.level == k).collect();
            let Some(widest) = here
                .iter()
                .map(|s| self.cell(s.op))
                .max_by_key(|c| c.layout.width)
            else {
                continue;
            };
            for bit in 0..bits {
                let (x, cell) = match here.iter().find(|s| s.bit == bit) {
                    Some(s) => (x0 + self.cell(s.op).layout.width, self.cell(s.op)),
                    None => (x0, widest),
                };
                if x < x1 {
                    out.push(Gap {
                        level: k,
                        bit,
                        x,
                        w: x1 - x,
                        cell,
                    });
                }
            }
        }
        out
    }
}

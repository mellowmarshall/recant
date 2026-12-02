//! The columns of a slice (issue #1083): one per level, left to right,
//! each the placed stage cell of its level's function, as wide as that
//! cell (the Toffoli's: the AND's 24 CPP, then the XOR's 74, flipped).
//! The bit rows stack them bottom to top, one cell height apart.

use recant_spice::lal2_chain::Op;

use crate::Generated;
use crate::slice_stage::Stage;

/// The slice's columns.
#[derive(Debug, Clone)]
pub struct Columns {
    /// The placed stage cell of each function, in the order of the first
    /// level that places it.
    pub cells: Vec<(Op, Generated)>,
    /// Each level's cell (its index in `cells`), from level 1.
    pub col: Vec<usize>,
    /// Each level's left x, from level 1, then the right end of the last.
    pub x: Vec<i64>,
}

impl Columns {
    /// The columns of `stages` (one function a level, as
    /// [`crate::slice_stage::stages`] gives them), each level's cell from
    /// `cell`.
    pub fn new(
        stages: &[Stage],
        cell: &dyn Fn(Op) -> Result<Generated, String>,
    ) -> Result<Columns, String> {
        let top = stages.iter().map(|s| s.level).max().unwrap_or(0);
        let mut ops = Vec::new();
        for k in 1..=top {
            let op = (stages.iter().find(|s| s.level == k))
                .map(|s| s.op)
                .ok_or(format!("level {k}: no stage"))?;
            ops.push(op);
        }
        let mut cells: Vec<(Op, Generated)> = Vec::new();
        let mut col = Vec::new();
        for op in ops {
            match cells.iter().position(|(o, _)| *o == op) {
                Some(i) => col.push(i),
                None => {
                    col.push(cells.len());
                    cells.push((op, cell(op)?));
                }
            }
        }
        let h = cells.first().map_or(0, |c| c.1.layout.height);
        if let Some((o, c)) = cells.iter().find(|c| c.1.layout.height != h) {
            return Err(format!(
                "Op::{o:?} cell {} tall, not {h}: the columns share one row height",
                c.layout.height
            ));
        }
        let mut c = Columns {
            cells,
            col,
            x: vec![0],
        };
        for k in 1..=top {
            let w = c.cell(k).layout.width;
            c.x.push(c.x[k - 1] + w);
        }
        Ok(c)
    }

    /// The cell of level `level`'s column.
    pub fn cell(&self, level: usize) -> &Generated {
        &self.cells[self.col[level - 1]].1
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
}

//! The tables the stage-2 sets are generated from (issue #23): the
//! measured records and the generated bank table. Each is tab-separated,
//! with `#` comment lines, a header row naming the columns, and named
//! `KEY<TAB>VALUE` lines before the header where a table has them.
//! Each table's writer states its columns:
//! - `data/lal2_datapath.tsv`: crates/recant-spice/src/lal2_datapath_tsv.rs
//!   (`recant-s2lal --datapath-tsv`, the #20 runs);
//! - `data/baseline_a.tsv`: crates/recant-baseline/src/energy_tsv.rs
//!   (`recant-baseline energy-tsv`, Baseline A);
//!   `data/baseline_a_crc32_table.tsv` (#341, the table-driven crc32, read
//!   by the core model's crc32 tests only) is written the same way;
//! - `model/bank_eta.tsv`: crates/recant-spice/src/bank_eta_tsv.rs
//!   (`recant-bank --tsv`, the #18 bank's circuit model on committed
//!   inputs: a generated file, #438);
//! - `data/lal2_restart.tsv`: crates/recant-spice/src/lal2_restart_tsv.rs
//!   (`recant-s2lal --restart-tsv`, the #301 runs);
//! - `data/lal2_front.tsv` (#419, the front end's decks, read by no
//!   stage-2 set yet): crates/recant-spice/src/lal2_front_tsv.rs
//!   (`recant-s2lal --front-tsv`).

use std::collections::HashMap;

/// The measured tables the stage-2 sets are made of, as
/// committed, for a reader that prices events from the same sources
/// (the Recant-Core model, #36): the #20 datapath runs.
pub const DATAPATH_TSV: &str = include_str!("../data/lal2_datapath.tsv");

/// Baseline A's energy per workload (#22).
pub const BASELINE_A_TSV: &str = include_str!("../data/baseline_a.tsv");

/// Baseline A's table-driven crc32 (#341), in a table of its own: its
/// run's `crc32_table` row and that run's bitwise `crc32` row (a check
/// against [`BASELINE_A_TSV`]'s). The stage-2 sets are not made from it.
pub const BASELINE_A_CRC32_TABLE_TSV: &str = include_str!("../data/baseline_a_crc32_table.tsv");

/// The #301 2LAL domain's stop and restart energies at TT 25 °C (the
/// switches' part [I]).
pub const RESTART_TSV: &str = include_str!("../data/lal2_restart.tsv");

/// The #419 decks of the front end: the register file's ports, thread
/// select and shared bit line, the index decoder and ID's comparators
/// (the row select in the arm a design choice [I]). No stage-2 set reads
/// it yet: wiring it into the core model is a follow-up.
pub const FRONT_TSV: &str = include_str!("../data/lal2_front.tsv");

/// The #740 hierarchical EXCH-RAM bank slices at 10 MHz (PR #745): the
/// `memory` class of a stage-2 set at a pick that has them ([`crate::exch`]).
pub const EXCH_HIER_TSV: &str = include_str!("../data/lal2_exch_hier.tsv");

const STACK_KEYS: usize = 8;

enum Keys<'a> {
    Stack([(usize, &'a str); STACK_KEYS], usize),
    Heap(Vec<(usize, &'a str)>),
}

impl<'a> Keys<'a> {
    fn as_slice(&self) -> &[(usize, &'a str)] {
        match self {
            Self::Stack(buf, len) => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

/// A table: its named values, its columns and its rows.
#[derive(Clone, Debug)]
pub struct Table {
    /// `KEY<TAB>VALUE` lines before the header.
    pub named: Vec<(String, String)>,
    /// The header's column names.
    pub columns: Vec<String>,
    /// The rows, one cell per column.
    pub rows: Vec<Vec<String>>,
    col_idx: HashMap<String, usize>,
}

impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        self.named == other.named && self.columns == other.columns && self.rows == other.rows
    }
}

impl Table {
    /// Read `text`; `first` is the first column's name, which marks the
    /// header row.
    pub fn parse(text: &str, first: &str) -> Result<Table, String> {
        let mut t = Table {
            named: Vec::new(),
            columns: Vec::new(),
            rows: Vec::new(),
            col_idx: HashMap::new(),
        };
        for (n, line) in text.lines().enumerate() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            if t.columns.is_empty() {
                let cells: Vec<String> = line.split('\t').map(str::to_string).collect();
                if cells.first().map(String::as_str) == Some(first) {
                    t.col_idx.reserve(cells.len());
                    for (idx, col) in cells.iter().enumerate() {
                        t.col_idx.entry(col.clone()).or_insert(idx);
                    }
                    t.columns = cells;
                } else if let Ok([k, v]) = <[String; 2]>::try_from(cells) {
                    t.named.push((k, v));
                } else {
                    return Err(format!("line {}: before the header", n + 1));
                }
            } else {
                let ncols = t.columns.len();
                let mut cells = Vec::with_capacity(ncols);
                cells.extend(line.split('\t').map(str::to_string));
                if cells.len() != ncols {
                    return Err(format!(
                        "line {}: {} cells, {} columns",
                        n + 1,
                        cells.len(),
                        ncols
                    ));
                }
                t.rows.push(cells);
            }
        }
        match t.columns.is_empty() {
            true => Err(format!("no header row (first column `{first}`)")),
            false => Ok(t),
        }
    }

    pub(crate) fn col(&self, name: &str) -> Result<usize, String> {
        self.col_idx
            .get(name)
            .copied()
            .ok_or_else(|| format!("no column `{name}`"))
    }

    pub(crate) fn parse_cell(row: usize, col: &str, cell: &str) -> Result<f64, String> {
        let x: f64 = cell
            .parse()
            .map_err(|_| format!("row {row} column `{col}`: `{cell}` is not a number"))?;
        if !x.is_finite() {
            let msg = format!("row {row} column `{col}`: `{cell}` is not finite");
            return Err(msg);
        }
        Ok(x)
    }

    fn resolve_keys<'a>(&self, want: &[(&str, &'a str)]) -> Result<Keys<'a>, String> {
        if want.len() <= STACK_KEYS {
            let mut buf = [(0, ""); STACK_KEYS];
            for (dst, &(col, val)) in buf.iter_mut().zip(want) {
                *dst = (self.col(col)?, val);
            }
            Ok(Keys::Stack(buf, want.len()))
        } else {
            let mut vec = Vec::with_capacity(want.len());
            for &(col, val) in want {
                vec.push((self.col(col)?, val));
            }
            Ok(Keys::Heap(vec))
        }
    }

    pub(crate) fn any_match(&self, want: &[(&str, &str)]) -> Result<bool, String> {
        let keys = self.resolve_keys(want)?;
        let keys = keys.as_slice();
        for r in &self.rows {
            if keys.iter().all(|(k, v)| r[*k] == *v) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn visit_matching<F>(&self, want: &[(&str, &str)], mut f: F) -> Result<(), String>
    where
        F: FnMut(usize, &[String]) -> Result<(), String>,
    {
        if want.is_empty() {
            for (index, r) in self.rows.iter().enumerate() {
                f(index, r)?;
            }
            return Ok(());
        }
        let keys = self.resolve_keys(want)?;
        let keys = keys.as_slice();
        for (index, r) in self.rows.iter().enumerate() {
            if keys.iter().all(|(k, v)| r[*k] == *v) {
                f(index, r)?;
            }
        }
        Ok(())
    }

    /// The rows where every `(column, value)` of `want` matches.
    pub fn select(&self, want: &[(&str, &str)]) -> Result<Vec<Row<'_>>, String> {
        if want.is_empty() {
            return Ok(self
                .rows
                .iter()
                .enumerate()
                .map(|(index, r)| Row {
                    t: self,
                    cells: r,
                    index,
                })
                .collect());
        }
        let keys = self.resolve_keys(want)?;
        let keys = keys.as_slice();
        Ok(self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| keys.iter().all(|(k, v)| r[*k] == *v))
            .map(|(index, r)| Row {
                t: self,
                cells: r,
                index,
            })
            .collect())
    }

    /// The one row matching `want`; refused if there is none or more.
    pub fn one(&self, want: &[(&str, &str)]) -> Result<Row<'_>, String> {
        let keys = self.resolve_keys(want)?;
        let keys = keys.as_slice();
        let mut found: Option<Row<'_>> = None;
        for (index, r) in self.rows.iter().enumerate() {
            if keys.iter().all(|(k, v)| r[*k] == *v) {
                if found.is_some() {
                    let mut n = 2usize;
                    for row in &self.rows[index + 1..] {
                        if keys.iter().all(|(k, v)| row[*k] == *v) {
                            n += 1;
                        }
                    }
                    return Err(format!("{n} rows match {want:?}, 1 expected"));
                }
                found = Some(Row {
                    t: self,
                    cells: r,
                    index,
                });
            }
        }
        found.ok_or_else(|| format!("0 rows match {want:?}, 1 expected"))
    }

    /// The named value `key`, as a finite number.
    pub fn named_num(&self, key: &str) -> Result<f64, String> {
        let v = self.named.iter().find(|(k, _)| k == key);
        let v = v.ok_or_else(|| format!("no `{key}` line"))?;
        let x: f64 =
            v.1.parse()
                .map_err(|_| format!("`{key}`: `{}` is not a number", v.1))?;
        if !x.is_finite() {
            return Err(format!("`{key}`: `{}` is not finite", v.1));
        }
        Ok(x)
    }
}

/// One row of a [`Table`].
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    t: &'a Table,
    cells: &'a [String],
    index: usize,
}

impl<'a> Row<'a> {
    /// The cell of column `name`, as written.
    pub fn cell(&self, name: &str) -> Result<&'a str, String> {
        Ok(self.cells[self.t.col(name)?].as_str())
    }

    /// The cell of column `name`, as a finite number.
    pub fn num(&self, name: &str) -> Result<f64, String> {
        let c = &self.cells[self.t.col(name)?];
        Table::parse_cell(self.index, name, c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonfinite_cells_and_named_values_are_rejected() {
        let t = Table::parse(
            "bad_inf\tinf\n\
             k\teta\n\
             a\tNaN\n\
             b\t-inf\n\
             c\t0.95\n",
            "k",
        )
        .expect("parses");
        let e_named = t.named_num("bad_inf").unwrap_err();
        assert!(
            e_named.contains("bad_inf") && e_named.contains("finite"),
            "{e_named}"
        );
        let r0 = t.one(&[("k", "a")]).expect("row 0");
        let e0 = r0.num("eta").unwrap_err();
        assert!(
            e0.contains("row 0") && e0.contains("eta") && e0.contains("finite"),
            "{e0}"
        );
        let r1 = t.one(&[("k", "b")]).expect("row 1");
        let e1 = r1.num("eta").unwrap_err();
        assert!(
            e1.contains("row 1") && e1.contains("eta") && e1.contains("finite"),
            "{e1}"
        );
        let r2 = t.one(&[("k", "c")]).expect("row 2");
        assert_eq!(r2.num("eta").expect("finite"), 0.95);
    }

    #[test]
    fn one_and_select_handle_zero_multi_and_wide_predicates() {
        let text = "c0\tc1\tc2\tc3\tc4\tc5\tc6\tc7\tc8\tval\n\
                    a\t1\t2\t3\t4\t5\t6\t7\t8\t10\n\
                    a\t1\t2\t3\t4\t5\t6\t7\t9\t20\n";
        let t1 = Table::parse(text, "c0").expect("t1");
        let t2 = Table::parse(text, "c0").expect("t2");
        assert_eq!(t1, t2);
        let e0 = t1.one(&[("c0", "z")]).unwrap_err();
        assert!(e0.contains("0 rows match"));
        let e2 = t1.one(&[("c0", "a")]).unwrap_err();
        assert!(e2.contains("2 rows match"));
        assert!(e2.contains("1 expected"));
        let wide = [
            ("c0", "a"),
            ("c1", "1"),
            ("c2", "2"),
            ("c3", "3"),
            ("c4", "4"),
            ("c5", "5"),
            ("c6", "6"),
            ("c7", "7"),
            ("c8", "9"),
        ];
        assert_eq!(t1.select(&wide).expect("wide select").len(), 1);
        let row = t1.one(&wide).expect("wide one");
        assert_eq!(row.num("val").unwrap(), 20.0);
        assert_eq!(t1.select(&[]).expect("all rows").len(), 2);
        let t3 = Table::parse("k\na\na\na\n", "k").expect("t3");
        let e3 = t3.one(&[("k", "a")]).unwrap_err();
        assert!(e3.contains("3 rows match"));
    }
}

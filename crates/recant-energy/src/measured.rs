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

/// A table: its named values, its columns and its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// `KEY<TAB>VALUE` lines before the header.
    pub named: Vec<(String, String)>,
    /// The header's column names.
    pub columns: Vec<String>,
    /// The rows, one cell per column.
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Read `text`; `first` is the first column's name, which marks the
    /// header row.
    pub fn parse(text: &str, first: &str) -> Result<Table, String> {
        let mut t = Table {
            named: Vec::new(),
            columns: Vec::new(),
            rows: Vec::new(),
        };
        for (n, line) in text.lines().enumerate() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let cells: Vec<String> = line.split('\t').map(str::to_string).collect();
            if t.columns.is_empty() {
                match cells.first().map(String::as_str) {
                    Some(c) if c == first => t.columns = cells,
                    _ if cells.len() == 2 => t.named.push((cells[0].clone(), cells[1].clone())),
                    _ => return Err(format!("line {}: before the header", n + 1)),
                }
            } else if cells.len() != t.columns.len() {
                return Err(format!(
                    "line {}: {} cells, {} columns",
                    n + 1,
                    cells.len(),
                    t.columns.len()
                ));
            } else {
                t.rows.push(cells);
            }
        }
        match t.columns.is_empty() {
            true => Err(format!("no header row (first column `{first}`)")),
            false => Ok(t),
        }
    }

    /// The index of column `name`.
    fn col(&self, name: &str) -> Result<usize, String> {
        self.columns
            .iter()
            .position(|c| c == name)
            .ok_or(format!("no column `{name}`"))
    }

    /// The rows where every `(column, value)` of `want` matches.
    pub fn select(&self, want: &[(&str, &str)]) -> Result<Vec<Row<'_>>, String> {
        let keys = want
            .iter()
            .map(|(c, v)| Ok((self.col(c)?, *v)))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(self
            .rows
            .iter()
            .filter(|r| keys.iter().all(|(k, v)| r[*k] == *v))
            .map(|r| Row { t: self, cells: r })
            .collect())
    }

    /// The one row matching `want`; refused if there is none or more.
    pub fn one(&self, want: &[(&str, &str)]) -> Result<Row<'_>, String> {
        let mut rs = self.select(want)?;
        match rs.len() {
            1 => Ok(rs.remove(0)),
            n => Err(format!("{n} rows match {want:?}, 1 expected")),
        }
    }

    /// The named value `key`, as a number.
    pub fn named_num(&self, key: &str) -> Result<f64, String> {
        let v = self.named.iter().find(|(k, _)| k == key);
        let v = v.ok_or(format!("no `{key}` line"))?;
        v.1.parse()
            .map_err(|_| format!("`{key}`: `{}` is not a number", v.1))
    }
}

/// One row of a [`Table`].
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    t: &'a Table,
    cells: &'a [String],
}

impl<'a> Row<'a> {
    /// The cell of column `name`, as written.
    pub fn cell(&self, name: &str) -> Result<&'a str, String> {
        Ok(self.cells[self.t.col(name)?].as_str())
    }

    /// The cell of column `name`, as a number.
    pub fn num(&self, name: &str) -> Result<f64, String> {
        let c = &self.cells[self.t.col(name)?];
        c.parse()
            .map_err(|_| format!("column `{name}`: `{c}` is not a number"))
    }
}

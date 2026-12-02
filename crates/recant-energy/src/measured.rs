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
        let mut rs = self.select(want)?;
        match rs.len() {
            1 => Ok(rs.remove(0)),
            n => Err(format!("{n} rows match {want:?}, 1 expected")),
        }
    }

    /// The named value `key`, as a finite number.
    pub fn named_num(&self, key: &str) -> Result<f64, String> {
        let v = self.named.iter().find(|(k, _)| k == key);
        let v = v.ok_or(format!("no `{key}` line"))?;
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
        let x: f64 = c
            .parse()
            .map_err(|_| format!("row {} column `{name}`: `{c}` is not a number", self.index))?;
        if !x.is_finite() {
            return Err(format!(
                "row {} column `{name}`: `{c}` is not finite",
                self.index
            ));
        }
        Ok(x)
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
}

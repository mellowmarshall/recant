//! View 8's input: committed SPICE verification records, read from the
//! files that hold them, with no figure copied into this crate.
//!
//! - Criterion 4 (#23 as restated for 2LAL, #301): the measured 2LAL
//!   domain stop and restart runs, `recant_energy::RESTART_TSV`
//!   ([`RESTART_PATH`]), whose columns `recant_spice::lal2_restart_tsv`
//!   writes; read with `recant_energy::measured::Table`.
//! - Gate 3c Law (b) `c1536` (#774): the recorded outcome in
//!   [`README_PATH`], recant-spice's record of the run: its verdict, its
//!   η table (high loop, slice / bank) with the two bars in the header,
//!   and the worst band per 256-cycle window.

use recant_energy::measured::Table;
use recant_spice::lal2_restart_tsv::COLUMNS;

/// The Criterion 4 record's repository path.
pub const RESTART_PATH: &str = "crates/recant-energy/data/lal2_restart.tsv";

/// The Gate 3c record's repository path.
pub const README_PATH: &str = "crates/recant-spice/README.md";

/// The Gate 3c record's text.
pub const README: &str = include_str!("../../recant-spice/README.md");

/// The Gate 3c section's heading.
pub const GATE3C: &str = "## Gate 3c Law (b) `c1536`";

/// One condition's restart record: corner, temperature (°C, as written)
/// and break-even idle length (cycles).
pub type Condition = (String, String, f64);

/// One pick's restart records.
#[derive(Clone, Debug, PartialEq)]
pub struct RestartPick {
    /// `clock_hz`, as written.
    pub hz: String,
    /// `flavor`.
    pub flavor: String,
    /// `vdd_v`, as written.
    pub vdd: String,
    /// Each condition: corners in the file's order, temperatures rising.
    pub conditions: Vec<Condition>,
}

impl RestartPick {
    /// The legend text, as `1 MHz SRAM 0.60 V`.
    pub fn label(&self) -> String {
        let mhz = self.hz.parse::<f64>().map(|h| h / 1e6).unwrap_or(0.0);
        format!("{mhz} MHz {} {} V", self.flavor, self.vdd)
    }
}

/// The restart records of `text` per pick, in the file's order, each
/// pick's conditions by corner (in the file's order) then rising
/// temperature; refused for columns that are not the writer's, a cell
/// that is not a number, or picks that do not share their conditions.
pub fn restart(text: &str) -> Result<Vec<RestartPick>, String> {
    let t = Table::parse(text, COLUMNS[0])?;
    if t.columns != COLUMNS {
        return Err(format!("{RESTART_PATH}: columns are not {COLUMNS:?}"));
    }
    let mut picks: Vec<RestartPick> = Vec::new();
    for row in t.select(&[])? {
        let (hz, flavor, vdd) = (
            row.cell("clock_hz")?,
            row.cell("flavor")?,
            row.cell("vdd_v")?,
        );
        let c = (
            row.cell("corner")?.to_string(),
            row.cell("temp_c")?.to_string(),
            row.num("breakeven_cycles")?,
        );
        let at = picks
            .iter()
            .position(|p| p.hz == hz && p.flavor == flavor && p.vdd == vdd);
        match at {
            Some(i) => picks[i].conditions.push(c),
            None => picks.push(RestartPick {
                hz: hz.to_string(),
                flavor: flavor.to_string(),
                vdd: vdd.to_string(),
                conditions: vec![c],
            }),
        }
    }
    let mut corners: Vec<String> = Vec::new();
    for c in picks.iter().flat_map(|p| &p.conditions) {
        if !corners.contains(&c.0) {
            corners.push(c.0.clone());
        }
    }
    for p in &mut picks {
        let mut keyed = Vec::new();
        for c in p.conditions.drain(..) {
            let t =
                c.1.parse::<f64>()
                    .map_err(|_| format!("temp_c `{}`", c.1))?;
            keyed.push((corners.iter().position(|k| *k == c.0), t, c));
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        p.conditions = keyed.into_iter().map(|k| k.2).collect();
    }
    fn keys(p: &RestartPick) -> Vec<(&str, &str)> {
        let all = p.conditions.iter();
        all.map(|(a, b, _)| (a.as_str(), b.as_str())).collect()
    }
    match picks.first() {
        Some(first) if picks.iter().all(|p| keys(p) == keys(first)) => Ok(picks),
        _ => Err(format!(
            "{RESTART_PATH}: no picks, or picks with other conditions"
        )),
    }
}

/// A row of the Gate 3c η table: its label and η (slice, bank).
pub type EtaRow = (String, f64, f64);

/// The Gate 3c record.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate3c {
    /// The verdict, as written.
    pub verdict: String,
    /// The bars: name and η (slice, bank), from the table header.
    pub bars: Vec<EtaRow>,
    /// The η rows.
    pub rows: Vec<EtaRow>,
    /// The worst band per 256-cycle window, %.
    pub band: Vec<f64>,
}

/// The text between the first backticks in `s`.
fn ticked(s: &str) -> Option<&str> {
    let a = s.find('`')? + 1;
    let b = s[a..].find('`')? + a;
    Some(&s[a..b])
}

/// `a / b` as two numbers.
fn pair(s: &str) -> Result<(f64, f64), String> {
    let num = |v: &str| {
        v.trim()
            .parse::<f64>()
            .map_err(|_| format!("`{s}`: not a / b"))
    };
    match s.split_once('/') {
        Some((a, b)) => Ok((num(a)?, num(b)?)),
        None => Err(format!("`{s}`: not a / b")),
    }
}

/// The cells of a Markdown table line.
fn cells(line: &str) -> Vec<&str> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(str::trim).collect()
}

/// The Gate 3c record in `text` (recant-spice's README); refused when its
/// section, verdict, η table or band line is not there.
pub fn gate3c(text: &str) -> Result<Gate3c, String> {
    let at = text
        .find(GATE3C)
        .ok_or(format!("{README_PATH}: no `{GATE3C}`"))?;
    let s = &text[at..];
    let none = |what: &str| format!("{README_PATH}: Gate 3c: no {what}");
    let v = s.find("c1536 VERDICT`: ").ok_or(none("verdict"))?;
    let verdict = ticked(&s[v + "c1536 VERDICT`: ".len() - 1..]).ok_or(none("verdict"))?;
    let lines: Vec<&str> = s.lines().collect();
    let head = lines
        .iter()
        .position(|l| l.starts_with("| eta (high loop, slice / bank) |"))
        .ok_or(none("η table"))?;
    let mut bars = Vec::new();
    for c in cells(lines[head]).into_iter().skip(2) {
        let (name, rest) = c.split_once('`').ok_or(none("bar"))?;
        let (a, b) = pair(rest.trim_end_matches('`'))?;
        bars.push((name.trim().to_string(), a, b));
    }
    let mut rows = Vec::new();
    for l in lines
        .get(head + 2..)
        .unwrap_or_default()
        .iter()
        .take_while(|l| l.starts_with('|'))
    {
        let c = cells(l);
        let (a, b) = pair(ticked(c.get(1).ok_or(none("η value"))?).ok_or(none("η"))?)?;
        rows.push((c[0].replace('`', ""), a, b));
    }
    let key = "Worst band per 256-cycle window: `";
    let w = s.find(key).ok_or(none("worst band"))? + key.len();
    let end = s[w..].find('`').ok_or(none("worst band"))? + w;
    let band = s[w..end]
        .trim_end_matches('%')
        .split(',')
        .map(|v| v.trim().trim_end_matches('%').trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| none("numeric worst band"))?;
    if bars.is_empty() || rows.is_empty() || band.is_empty() {
        return Err(none("bars, η rows or bands"));
    }
    Ok(Gate3c {
        verdict: verdict.to_string(),
        bars,
        rows,
        band,
    })
}

/// The committed records: Criterion 4's picks and the Gate 3c record.
pub fn committed() -> Result<(Vec<RestartPick>, Gate3c), String> {
    Ok((restart(recant_energy::RESTART_TSV)?, gate3c(README)?))
}

#[cfg(test)]
mod tests {
    use super::{GATE3C, gate3c};

    #[test]
    fn gate3c_header_at_eof_returns_err_without_panic() {
        let header = "| eta (high loop, slice / bank) | val | Bar `0.5 / 0.5` |";
        let at_last = format!("{GATE3C}\n`c1536 VERDICT`: `PASS`\n{header}");
        assert!(gate3c(&at_last).is_err());

        let at_penult = format!("{at_last}\n| --- | --- | --- |");
        assert!(gate3c(&at_penult).is_err());
    }
}

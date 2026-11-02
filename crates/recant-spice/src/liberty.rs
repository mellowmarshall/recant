//! A cell's NLDM delay tables and leakage from a Liberty (`.lib`) file.
//!
//! Only what the characterization comparison needs: the library units and
//! thresholds, and for one cell its `leakage_power` groups and the
//! `cell_rise`, `cell_fall`, `rise_transition` and `fall_transition` tables
//! of its first timing arc.

/// A two-dimensional NLDM table: `values[i][j]` at `index_1[i]` (input
/// transition) and `index_2[j]` (output load).
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// Input transition times, in the library time unit.
    pub index_1: Vec<f64>,
    /// Output loads, in the library capacitance unit.
    pub index_2: Vec<f64>,
    /// Table values, one row per `index_1` entry.
    pub values: Vec<Vec<f64>>,
}

/// One `leakage_power` group: its `when` condition (if any) and value.
#[derive(Debug, Clone, PartialEq)]
pub struct Leakage {
    /// The Boolean condition, as written, or `None` for the state-average.
    pub when: Option<String>,
    /// The leakage power, in the library leakage power unit.
    pub value: f64,
    /// The supply pin it is drawn from (`related_pg_pin`), if given.
    pub pg_pin: Option<String>,
}

/// The parts of a Liberty cell the comparison uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// All `leakage_power` groups, in file order.
    pub leakage: Vec<Leakage>,
    /// Output rising: 50% input to 50% output.
    pub cell_rise: Table,
    /// Output falling: 50% input to 50% output.
    pub cell_fall: Table,
    /// Output rise time between the slew thresholds.
    pub rise_transition: Table,
    /// Output fall time between the slew thresholds.
    pub fall_transition: Table,
    /// The `driver_waveform_rise` of the cell's first input pin, if any.
    pub driver_rise: Option<String>,
    /// The `driver_waveform_fall` of the cell's first input pin, if any.
    pub driver_fall: Option<String>,
}

/// A `normalized_driver_waveform`: the input waveform the characterization
/// drove the cell with. Row `i` belongs to input transition `index_1[i]`;
/// `values[i][k]` is the time at which the input has completed the fraction
/// `index_2[k]` of its swing.
pub type Waveform = Table;

/// The value of a simple attribute `name : value;` in `lib`, unquoted.
/// The name must start a statement, so `capacitance` does not match
/// `rise_capacitance`.
pub fn attribute<'a>(lib: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name} :");
    let mut from = 0;
    loop {
        let at = from + lib[from..].find(&key)?;
        let starts = lib[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || c == '{' || c == ';');
        if starts {
            let i = at + key.len();
            let end = lib[i..].find(';')? + i;
            return Some(lib[i..end].trim().trim_matches('"'));
        }
        from = at + key.len();
    }
}

/// Read `cell (NAME)` from a Liberty file, or `None` if it or one of its
/// tables is missing.
pub fn cell(lib: &str, name: &str) -> Option<Cell> {
    let start = lib.find(&format!("cell ({name})"))?;
    let body = group_body(lib, start)?;
    Some(Cell {
        leakage: leakage(body),
        cell_rise: table(body, "cell_rise")?,
        cell_fall: table(body, "cell_fall")?,
        rise_transition: table(body, "rise_transition")?,
        fall_transition: table(body, "fall_transition")?,
        driver_rise: attribute(body, "driver_waveform_rise").map(str::to_string),
        driver_fall: attribute(body, "driver_waveform_fall").map(str::to_string),
    })
}

/// The `capacitance` of input `pin` of `cell (NAME)`, as written (library
/// capacitance unit), or `None` if the cell, the pin or the value is missing.
pub fn pin_capacitance<'a>(lib: &'a str, name: &str, pin: &str) -> Option<&'a str> {
    let start = lib.find(&format!("cell ({name})"))?;
    let body = group_body(lib, start)?;
    let at = body.find(&format!("pin ({pin})"))?;
    attribute(group_body(body, at)?, "capacitance")
}

/// The library-level `normalized_driver_waveform` named `name`.
pub fn driver_waveform(lib: &str, name: &str) -> Option<Waveform> {
    let key = format!("driver_waveform_name : \"{name}\";");
    let at = lib.find(&key)?;
    let start = lib[..at].rfind("normalized_driver_waveform (")?;
    let g = group_body(lib, start)?;
    Some(Table {
        index_1: numbers(quoted(g, "index_1")?.first()?),
        index_2: numbers(quoted(g, "index_2")?.first()?),
        values: quoted(g, "values")?.iter().map(|r| numbers(r)).collect(),
    })
}

/// The text between the braces of the group that starts at `start`.
fn group_body(lib: &str, start: usize) -> Option<&str> {
    let open = lib[start..].find('{')? + start;
    let mut depth = 0usize;
    for (i, ch) in lib[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&lib[open + 1..open + i]);
                }
            }
            _ => {}
        }
    }
    None
}

fn leakage(body: &str) -> Vec<Leakage> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = body[from..].find("leakage_power ()") {
        let start = from + i;
        let Some(g) = group_body(body, start) else {
            break;
        };
        if let Some(value) = attribute(g, "value").and_then(|v| v.parse().ok()) {
            out.push(Leakage {
                when: attribute(g, "when").map(str::to_string),
                value,
                pg_pin: attribute(g, "related_pg_pin").map(str::to_string),
            });
        }
        from = start + 1;
    }
    out
}

fn table(body: &str, name: &str) -> Option<Table> {
    let start = body.find(&format!("{name} ("))?;
    let g = group_body(body, start)?;
    Some(Table {
        index_1: numbers(quoted(g, "index_1")?.first()?),
        index_2: numbers(quoted(g, "index_2")?.first()?),
        values: quoted(g, "values")?.iter().map(|r| numbers(r)).collect(),
    })
}

/// The quoted strings of the complex attribute `name ( "..", ".." );`.
fn quoted<'a>(g: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let i = g.find(&format!("{name} ("))?;
    let end = g[i..].find(");")? + i;
    Some(g[i..end].split('"').skip(1).step_by(2).collect())
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

//! A parameter set and its text form, the one statement of the format.
//! One value per line; `#` starts a comment line; blank lines are skipped:
//!
//! ```text
//! calibration    CALIBRATED|UNCALIBRATED  NAME  gate-open|gate-closed  SOURCE
//! assume         NAME  SOURCE        an [I] input of the set's composition (any number)
//! omitted        SOURCE              what no figure of the set includes (at most one)
//! E_cell/E_CMOS  LO..HI | X   [TAG]  SOURCE
//! D/E_CMOS       LO..HI | X   [TAG]  SOURCE
//! eta            X,X,...      [TAG]  SOURCE      the η points, each in (0, 1]
//! class NAME  data|step  rev|cmos  LO..HI | X  [TAG]  SOURCE
//! ```
//!
//! TAG is one of [`Tag`]'s names (a name may hold spaces: `[SIM on I]`)
//! and SOURCE is the rest of the line; both are required, so no value is a
//! hidden constant, and a SOURCE does not start with a second tag. A set
//! may say CALIBRATED only if the simulation gate (#23) is closed
//! (`gate-closed`; #24's rule: until then every result is UNCALIBRATED)
//! and none of E_cell, D and η is [I], [P] or [S]: each of the three must
//! come from our simulation ([SIM] or [SIM on I]). NAME has no spaces. A range's low end is at most its high end;
//! every value is finite and not negative, with digits at both ends. Each
//! name and each η point is given once, and the three model inputs must
//! all be there.
//! [`crate::estimate`] then refuses a class the profile counts with no
//! `class` line, and a `class` line for a class it does not count.

/// Where a value comes from (#142's evidence tags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// A primary source.
    P,
    /// A secondary source.
    S,
    /// A published result from simulation, not hardware.
    PSim,
    /// Our inference or estimate.
    I,
    /// Local Track 2 simulation.
    Sim,
    /// Local Track 2 simulation on assumed ([I]) inputs.
    SimOnI,
}

/// Every tag with its name, as the file and the outputs write it.
pub const TAGS: [(Tag, &str); 6] = [
    (Tag::P, "P"),
    (Tag::S, "S"),
    (Tag::PSim, "P-sim"),
    (Tag::I, "I"),
    (Tag::Sim, "SIM"),
    (Tag::SimOnI, "SIM on I"),
];

impl Tag {
    /// The tag's name, without brackets.
    pub fn name(self) -> &'static str {
        TAGS.iter()
            .find(|(t, _)| *t == self)
            .map_or("?", |(_, n)| n)
    }
}

/// A value: a range (low = high for a point), its tag and its source.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    /// The low end.
    pub lo: f64,
    /// The high end.
    pub hi: f64,
    /// Where it comes from.
    pub tag: Tag,
    /// The source, as the file states it.
    pub source: String,
}

/// What one step of a class costs, in units of E_CMOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// K·E_rev: on the adiabatic datapath.
    Rev,
    /// K·E_CMOS: nothing recovered.
    Cmos,
}

/// A class's cost per step.
#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    /// The class, as `recant profile` names it.
    pub class: String,
    /// A data operation of #142's model (`data`), or a step it left out
    /// (`step`).
    pub data: bool,
    /// What the factor multiplies.
    pub base: Base,
    /// The factor K.
    pub k: Value,
}

/// What a parameter set says of itself (its `calibration` line).
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    /// CALIBRATED (true) or UNCALIBRATED.
    pub calibrated: bool,
    /// The set's name, e.g. `stage2-10MHz`.
    pub name: String,
    /// Whether the simulation gate was closed when the set was made.
    pub gate_closed: bool,
    /// Where the set comes from.
    pub source: String,
}

/// A parameter set.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// What the set says of itself.
    pub calibration: Calibration,
    /// The [I] inputs of the set's composition (`assume` lines): name and
    /// source.
    pub assumptions: Vec<(String, String)>,
    /// What no figure of the set includes (the `omitted` line).
    pub omitted: Option<String>,
    /// E_cell/E_CMOS: the cell's own loss per operation.
    pub e_cell: Value,
    /// D/E_CMOS: the energy the clock circulates per operation.
    pub d: Value,
    /// The η points (each one a column of the output), with their tag and
    /// source; `lo`/`hi` of the value are the lowest and highest point.
    pub eta: (Vec<f64>, Value),
    /// The cost of each class.
    pub costs: Vec<Cost>,
}

/// The names of the model inputs in the file and the outputs.
pub const E_CELL: &str = "E_cell/E_CMOS";
/// See [`E_CELL`].
pub const D: &str = "D/E_CMOS";
/// See [`E_CELL`].
pub const ETA: &str = "eta";
/// The name of the calibration line.
pub const CALIBRATION: &str = "calibration";
/// The label of a calibrated set.
pub const CALIBRATED: &str = "CALIBRATED";
/// The label of a set that is not calibrated.
pub const UNCALIBRATED: &str = "UNCALIBRATED";
/// The name of an assumption line.
pub const ASSUME: &str = "assume";
/// The name of the omitted line.
pub const OMITTED: &str = "omitted";

/// A number: finite and not negative, its digits at both ends (so
/// `0.01...5` is not read as `0.01..0.5`).
fn number(s: &str) -> Result<f64, String> {
    let digits = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    match s.parse::<f64>() {
        Ok(x)
            if x.is_finite()
                && x >= 0.0
                && digits(s.chars().next())
                && digits(s.chars().last()) =>
        {
            Ok(x)
        }
        _ => Err(format!("`{s}` is not a finite number >= 0")),
    }
}

/// `LO..HI` or `X`.
fn range(s: &str) -> Result<(f64, f64), String> {
    let (lo, hi) = match s.split_once("..") {
        Some((a, b)) => (number(a)?, number(b)?),
        None => (number(s)?, number(s)?),
    };
    match lo <= hi {
        true => Ok((lo, hi)),
        false => Err(format!("`{s}`: the low end is above the high end")),
    }
}

/// `[TAG]`.
fn tag(s: &str) -> Result<Tag, String> {
    let name = s.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
    TAGS.iter()
        .find(|(_, n)| Some(*n) == name)
        .map(|(t, _)| *t)
        .ok_or_else(|| {
            let names: Vec<&str> = TAGS.iter().map(|(_, n)| *n).collect();
            format!("`{s}` is not a tag: [{}]", names.join("], ["))
        })
}

/// The words of a line before its source, and the source (the rest of the
/// line after `N` words).
fn split<const N: usize>(line: &str) -> Result<([&str; N], &str), String> {
    let mut rest = line.trim_start();
    let mut words = [""; N];
    for slot in &mut words {
        let end = match rest.starts_with('[') {
            true => rest.find(']').map_or(rest.len(), |k| k + 1),
            false => rest.find(char::is_whitespace).unwrap_or(rest.len()),
        };
        if end == 0 {
            return Err(format!("{N} fields and a source expected"));
        }
        *slot = &rest[..end];
        rest = rest[end..].trim_start();
    }
    let first = match rest.starts_with('[') {
        true => rest.find(']').map_or(rest, |k| &rest[..=k]),
        false => rest.split_whitespace().next().unwrap_or_default(),
    };
    match rest.trim() {
        "" => Err("no source: every value states its source".into()),
        _ if first
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|name| TAGS.iter().any(|(_, n)| *n == name)) =>
        {
            Err(format!("a second tag `{first}`: one tag per value"))
        }
        s => Ok((words, s)),
    }
}

/// One line's value from its range and tag words and its source.
fn value(r: &str, t: &str, source: &str) -> Result<Value, String> {
    let (lo, hi) = range(r)?;
    Ok(Value {
        lo,
        hi,
        tag: tag(t)?,
        source: source.to_string(),
    })
}

/// The η points: each in (0, 1], each once.
fn etas(s: &str) -> Result<Vec<f64>, String> {
    let mut points: Vec<f64> = Vec::new();
    for x in s.split(',') {
        match number(x)? {
            e if points.contains(&e) => return Err(format!("eta `{x}` is given twice")),
            e if e > 0.0 && e <= 1.0 => points.push(e),
            _ => return Err(format!("eta `{x}` is not in (0, 1]")),
        }
    }
    Ok(points)
}

/// One `class` line.
fn class(line: &str) -> Result<Cost, String> {
    let (w, source) = split::<6>(line)?;
    let data = match w[2] {
        "data" => true,
        "step" => false,
        x => return Err(format!("`{x}`: data or step")),
    };
    let base = match w[3] {
        "rev" => Base::Rev,
        "cmos" => Base::Cmos,
        x => return Err(format!("`{x}`: rev or cmos")),
    };
    Ok(Cost {
        class: w[1].to_string(),
        data,
        base,
        k: value(w[4], w[5], source)?,
    })
}

/// The `class` lines of `text` alone (comments and blank lines skipped;
/// any other line refused): the class costs a parameter set takes.
pub fn classes(text: &str) -> Result<Vec<Cost>, String> {
    let mut costs: Vec<Cost> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let at = |e: String| format!("line {}: {e}", n + 1);
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.split_whitespace().next() != Some("class") {
            return Err(at("only `class` lines here".into()));
        }
        let c = class(t).map_err(at)?;
        if costs.iter().any(|x| x.class == c.class) {
            return Err(at(format!("class `{}` is given twice", c.class)));
        }
        costs.push(c);
    }
    Ok(costs)
}

/// One `calibration` line.
fn calibration(line: &str) -> Result<Calibration, String> {
    let (w, source) = split::<4>(line)?;
    let calibrated = match w[1] {
        CALIBRATED => true,
        UNCALIBRATED => false,
        x => return Err(format!("`{x}`: {CALIBRATED} or {UNCALIBRATED}")),
    };
    let gate_closed = match w[3] {
        "gate-closed" => true,
        "gate-open" => false,
        x => return Err(format!("`{x}`: gate-open or gate-closed")),
    };
    if calibrated && !gate_closed {
        return Err(format!(
            "a {CALIBRATED} set needs the simulation gate closed (#24): this one says gate-open"
        ));
    }
    Ok(Calibration {
        calibrated,
        name: w[2].to_string(),
        gate_closed,
        source: source.to_string(),
    })
}

/// Read a parameter set (the module doc states the format).
pub fn parse(text: &str) -> Result<Params, String> {
    let (mut e_cell, mut d, mut eta, mut cal) = (None, None, None, None);
    let (mut assumptions, mut omitted): (Vec<(String, String)>, Option<String>) =
        (Vec::new(), None);
    let mut costs: Vec<Cost> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let at = |e: String| format!("line {}: {e}", n + 1);
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let name = t.split_whitespace().next().unwrap_or_default();
        let twice = || at(format!("`{name}` is given twice"));
        match name {
            ASSUME => {
                let (w, source) = split::<2>(t).map_err(at)?;
                if assumptions.iter().any(|(n, _)| n == w[1]) {
                    return Err(at(format!("assumption `{}` is given twice", w[1])));
                }
                assumptions.push((w[1].to_string(), source.to_string()));
            }
            OMITTED => {
                if omitted.is_some() {
                    return Err(twice());
                }
                omitted = Some(split::<1>(t).map_err(at)?.1.to_string());
            }
            CALIBRATION => {
                if cal.is_some() {
                    return Err(twice());
                }
                cal = Some(calibration(t).map_err(at)?);
            }
            "class" => {
                let c = class(t).map_err(at)?;
                if costs.iter().any(|x| x.class == c.class) {
                    return Err(at(format!("class `{}` is given twice", c.class)));
                }
                costs.push(c);
            }
            ETA => {
                if eta.is_some() {
                    return Err(twice());
                }
                let (w, source) = split::<3>(t).map_err(at)?;
                let points = etas(w[1]).map_err(at)?;
                let lo = points.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = points.iter().copied().fold(0.0, f64::max);
                let v = Value {
                    lo,
                    hi,
                    tag: tag(w[2]).map_err(at)?,
                    source: source.to_string(),
                };
                eta = Some((points, v));
            }
            E_CELL | D => {
                let slot = if name == E_CELL { &mut e_cell } else { &mut d };
                if slot.is_some() {
                    return Err(twice());
                }
                let (w, source) = split::<3>(t).map_err(at)?;
                *slot = Some(value(w[1], w[2], source).map_err(at)?);
            }
            _ => return Err(at(format!("unknown name `{name}`"))),
        }
    }
    let need = |name: &str| format!("no `{name}` line");
    let p = Params {
        calibration: cal.ok_or_else(|| need(CALIBRATION))?,
        assumptions,
        omitted,
        e_cell: e_cell.ok_or_else(|| need(E_CELL))?,
        d: d.ok_or_else(|| need(D))?,
        eta: eta.ok_or_else(|| need(ETA))?,
        costs,
    };
    let measured = |v: &Value| matches!(v.tag, Tag::Sim | Tag::SimOnI);
    let inputs = [(E_CELL, &p.e_cell), (D, &p.d), (ETA, &p.eta.1)];
    match inputs.iter().find(|(_, v)| !measured(v)) {
        Some((n, v)) if p.calibration.calibrated => Err(format!(
            "`{n}` is [{}]: a {CALIBRATED} set takes E_cell, D and eta from our simulation",
            v.tag.name()
        )),
        _ => Ok(p),
    }
}

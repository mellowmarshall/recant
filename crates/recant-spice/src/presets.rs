//! The ASAP7 values of `recant-sim`'s node presets, generated from the
//! Liberty characterization so they are never copied by hand (PLAYBOOK §4).
//!
//! Each value is emitted as the library's number times its declared unit, so
//! a change of either in the Liberty file shows up in the generated file.

use crate::liberty;

/// The cell whose input capacitance and leakage the preset takes.
pub const CELL: &str = "INVx1_ASAP7_75t_L";

/// The leakage state the preset takes: input low, output high, so the
/// leakage is the off NMOS's, drawn from VDD.
pub const LEAKAGE_WHEN: &str = "(!A * Y)";

/// The SI factor of an SI prefix letter (`f`, `p`, `n`, `u`, `m`, none, `k`).
fn prefix(p: &str) -> Option<&'static str> {
    Some(match p {
        "f" => "1e-15",
        "p" => "1e-12",
        "n" => "1e-9",
        "u" => "1e-6",
        "m" => "1e-3",
        "" => "1.0",
        "k" => "1e3",
        _ => return None,
    })
}

/// A library number as a Rust float literal. `{:?}` prints the shortest
/// text that parses back to the same `f64`, so the constant is exact.
fn float_lit(s: &str) -> Result<String, String> {
    match s.trim().parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(format!("{v:?}")),
        _ => Err(format!("not a number: {s:?}")),
    }
}

/// A unit's factor: its number times its prefix, written as just the prefix
/// when the number is 1.
fn factor(n: &str, prefix: &str) -> Result<String, String> {
    let n = float_lit(n)?;
    Ok(if n == "1.0" {
        prefix.to_string()
    } else {
        format!("{n} * {prefix}")
    })
}

/// The Rust expression of a unit attribute such as `"1pW"` in base units
/// (`W`), e.g. `1.0 * 1e-12`.
fn unit(lib: &str, name: &str, base: &str) -> Result<String, String> {
    let v = liberty::attribute(lib, name).ok_or(format!("library has no {name}"))?;
    let digits = v
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(v.len());
    let rest = v[digits..]
        .strip_suffix(base)
        .ok_or(format!("library {name} {v:?} is not in {base}"))?;
    let f = prefix(rest).ok_or(format!("library {name} {v:?} has an unknown prefix"))?;
    factor(&v[..digits], f)
}

/// The capacitive load unit, written `capacitive_load_unit (1,ff);`.
fn cap_unit(lib: &str) -> Result<String, String> {
    let key = "capacitive_load_unit (";
    let i = lib.find(key).ok_or("library has no capacitive_load_unit")? + key.len();
    let inner = &lib[i..i + lib[i..]
        .find(')')
        .ok_or("unterminated capacitive_load_unit")?];
    let (n, u) = inner
        .split_once(',')
        .ok_or("malformed capacitive_load_unit")?;
    let p = u.trim().to_ascii_lowercase();
    let p = p
        .strip_suffix('f')
        .ok_or(format!("capacitive_load_unit {inner:?} is not in farads"))?;
    let f = prefix(p).ok_or(format!(
        "capacitive_load_unit {inner:?} has an unknown prefix"
    ))?;
    factor(n.trim(), f)
}

/// The Rust source of the generated preset file for the Liberty text `lib`
/// read from `source` (the path in the marker).
pub fn asap7_source(lib: &str, source: &str) -> Result<String, String> {
    let vdd =
        float_lit(liberty::attribute(lib, "nom_voltage").ok_or("library has no nom_voltage")?)?;
    let volt = unit(lib, "voltage_unit", "V")?;
    let cap = float_lit(
        liberty::pin_capacitance(lib, CELL, "A")
            .ok_or(format!("no pin A capacitance in {CELL}"))?,
    )?;
    let cell = liberty::cell(lib, CELL).ok_or(format!("library has no cell {CELL}"))?;
    let leak = cell
        .leakage
        .iter()
        .find(|l| l.when.as_deref() == Some(LEAKAGE_WHEN) && l.pg_pin.as_deref() == Some("VDD"))
        .ok_or(format!("{CELL} has no {LEAKAGE_WHEN} VDD leakage"))?;
    let leak_text = format!("{:?}", leak.value);
    Ok(format!(
        "// GENERATED from {source} by crates/recant-spice (recant-presets); do not edit\n\
         //! The ASAP7 values of [`crate::presets::ASAP7`] that come from the Liberty\n\
         //! characterization ({CELL}), in SI units: each is the value as the\n\
         //! library writes it times the library's declared unit.\n\
         \n\
         /// `nom_voltage` (V).\n\
         pub const NOM_VOLTAGE_V: f64 = {vdd} * {volt};\n\
         \n\
         /// Input capacitance of pin A of `{CELL}` (F).\n\
         pub const INVX1_INPUT_F: f64 = {cap} * {cu};\n\
         \n\
         /// Leakage power of `{CELL}` in the `{LEAKAGE_WHEN}` state, drawn from VDD (W).\n\
         pub const INVX1_LEAKAGE_W: f64 = {leak_text} * {lu};\n",
        cu = cap_unit(lib)?,
        lu = unit(lib, "leakage_power_unit", "W")?,
    ))
}

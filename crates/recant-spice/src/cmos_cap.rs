//! The capacitance of the CMOS cells the 2LAL cells are compared with
//! (issue #17, for the total `k_C` of [`crate::wire_preset`]): the input
//! pin's, from the cell's Liberty file (as the 2LAL gate load, #88), and
//! the output node's own, measured on the ASAP7 PEX cell (devices and
//! in-cell extracted wiring) by the method of [`crate::tgate_cap`] (#94).
//!
//! **Method** ([`measure_self`]). The PEX cell at its operating point with
//! a 1 V small-signal source on `Y` and its inputs held at a level, so the
//! cell drives `Y`; ngspice's `.ac` admittance at [`tgate_cap::FREQ`]
//! gives `C = Im(Y)/ω` (the output devices' diffusion and overlap and the
//! in-cell wiring, counted once, the inputs being AC ground). The value is
//! the mean over the two input levels (both states switch). The devices are
//! the flavor's cards with the #94 fitted shifts of the τ_stage row. The
//! deck keeps the INVx1 PEX decks' options (`gmin` only): with the tighter
//! tolerances of [`devices::header`] the PEX cell's operating point does
//! not converge. The same deck on input `A` gives its static gate
//! capacitance, below the Liberty value (a transition's charge); the
//! Liberty value is used.

use std::fmt::Write as _;

use crate::deck::{GMIN, Tools};
#[cfg(doc)]
use crate::devices;
use crate::{ngspice, pex, tgate_cap};

/// The column names, in order.
pub const COLUMNS: [&str; 7] = [
    "cell", "flavor", "corner", "temp_c", "vdd_v", "c_in_f", "c_self_f",
];

/// The pins of a converted PEX subcircuit `cell` in `netlist`, in order.
pub fn pins(netlist: &str, cell: &str) -> Result<Vec<String>, String> {
    let head = format!(".subckt {cell} ");
    let line = netlist
        .lines()
        .find(|l| l.starts_with(&head))
        .ok_or(format!("no {cell} subcircuit"))?;
    Ok(line.split_whitespace().skip(2).map(String::from).collect())
}

/// The deck measuring pin `pin` (`A` or `Y`) of `cell` (converted PEX text
/// `sub`) with the inputs at `level` (volts), at `vdd` and `temp` °C;
/// prints `c_pin` (F) and `g_pin` (S).
pub fn deck(
    tools: &Tools,
    sub: &str,
    cell: &str,
    pin: &str,
    level: f64,
    vdd: f64,
    temp: f64,
) -> Result<String, String> {
    let pins = pins(sub, cell)?;
    let node = |p: &str| match p {
        "VSS" => "0".to_string(),
        "VDD" => "vdd".to_string(),
        p => p.to_ascii_lowercase(),
    };
    let mut src = String::new();
    for p in pins
        .iter()
        .filter(|p| !matches!(p.as_str(), "VSS" | "VDD" | "Y"))
    {
        let v = if pin == "A" && p != "A" { vdd } else { level };
        let ac = if p == pin { " ac 1" } else { "" };
        let _ = writeln!(src, "V{} {} 0 dc {v}{ac}", node(p), node(p));
    }
    if pin == "Y" {
        // the driven level: a buffer and an AND follow their inputs
        let _ = writeln!(src, "Vy y 0 dc {level} ac 1");
    }
    let x: Vec<String> = pins.iter().map(|p| node(p)).collect();
    let v = format!("v{}", pin.to_ascii_lowercase());
    Ok(format!(
        "* CMOS cell pin capacitance\n.include {}\n.temp {temp}\n.options gmin={GMIN}\n\
         Vdd vdd 0 {vdd}\n{sub}X1 {} {cell}\n{src}.control\npre_osdi {}\n\
         ac lin 1 {f} {f}\nlet c_pin = -imag(i({v}))/(2*pi*{f})\n\
         let g_pin = -real(i({v}))\nprint c_pin\nprint g_pin\n.endc\n.end\n",
        tools.models.display(),
        x.join(" "),
        tools.osdi.display(),
        f = tgate_cap::FREQ
    ))
}

/// `C_self` of `cell` from the PEX netlist text `netlist`, farads (see
/// the module notes). Fails unless each capacitance and conductance is
/// positive and finite (ngspice can return a failed operating point
/// without an error).
pub fn measure_self(
    tools: &Tools,
    netlist: &str,
    cell: &str,
    vdd: f64,
    temp: f64,
) -> Result<f64, String> {
    let sub = pex::extract(netlist, cell).ok_or(format!("no {cell} in the PEX netlist"))?;
    let mut mean = 0.0;
    for level in [0.0, vdd] {
        let d = deck(tools, &sub, cell, "Y", level, vdd, temp)?;
        let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &d).map_err(|e| e.to_string())?;
        let v = ngspice::values(&out);
        match (v.get("c_pin"), v.get("g_pin")) {
            (Some(&c), Some(&g)) if c.is_finite() && c > 0.0 && g.is_finite() && g > 0.0 => {
                mean += 0.5 * c
            }
            _ => return Err(format!("{cell} output at input {level} V failed:\n{out}")),
        }
    }
    Ok(mean)
}

/// One summary row's text.
pub fn row(cell: &str, flavor: &str, corner: &str, temp: f64, vdd: f64, c: (f64, f64)) -> String {
    format!(
        "{cell}\t{flavor}\t{corner}\t{temp}\t{vdd:.2}\t{:.6e}\t{:.6e}",
        c.0, c.1
    )
}

/// The summary file text: a head of `#` lines, the column names, the rows.
pub fn tsv(head: &str, rows: &[String]) -> String {
    let mut s = String::new();
    for l in head.lines() {
        let _ = writeln!(s, "# {l}");
    }
    let _ = writeln!(s, "{}", COLUMNS.join("\t"));
    for r in rows {
        let _ = writeln!(s, "{r}");
    }
    s
}

/// `(C_in, C_self)` of the row of `cell` (full name) in a summary text.
pub fn find(text: &str, cell: &str) -> Result<(f64, f64), String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let head: Vec<&str> = lines
        .next()
        .ok_or("empty CMOS capacitance summary")?
        .split('\t')
        .collect();
    if head != COLUMNS {
        return Err(format!(
            "CMOS capacitance columns {head:?}, expected {COLUMNS:?}"
        ));
    }
    let f: Vec<&str> = lines
        .map(|l| l.split('\t').collect::<Vec<&str>>())
        .find(|f| f.first() == Some(&cell))
        .ok_or(format!("no {cell} row in the CMOS capacitance summary"))?;
    let num = |i: usize| -> Result<f64, String> {
        f.get(i)
            .and_then(|s| s.parse().ok())
            .ok_or(format!("{cell} row: bad {}", COLUMNS[i]))
    };
    Ok((num(5)?, num(6)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = ".subckt AND2x2_ASAP7_75t_L VSS VDD B A Y\nN0 x y z w nmos_lvt\n.ends\n";

    #[test]
    fn decks_and_summary() {
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        };
        let cell = "AND2x2_ASAP7_75t_L";
        assert_eq!(pins(SUB, cell).unwrap(), ["VSS", "VDD", "B", "A", "Y"]);
        let a = deck(&tools, SUB, cell, "A", 0.0, 0.7, 25.0).unwrap();
        assert!(a.contains("X1 0 vdd b a y AND2x2_ASAP7_75t_L\n"), "{a}");
        assert!(a.contains("Vb b 0 dc 0.7\nVa a 0 dc 0 ac 1\n"), "{a}");
        assert!(
            !a.contains("Vy ")
                && a.contains("i(va)")
                && a.contains(&format!(".options gmin={GMIN}\n"))
        );
        let y = deck(&tools, SUB, cell, "Y", 0.7, 0.7, 25.0).unwrap();
        assert!(
            y.contains("Vb b 0 dc 0.7\nVa a 0 dc 0.7\nVy y 0 dc 0.7 ac 1\n"),
            "{y}"
        );
        assert!(deck(&tools, SUB, "BUFx2", "A", 0.0, 0.7, 25.0).is_err());
        let text = tsv(
            "real tool output",
            &[row(cell, "LVT", "TT", 25.0, 0.7, (5e-16, 4e-16))],
        );
        assert!(text.contains("AND2x2_ASAP7_75t_L\tLVT\tTT\t25\t0.70\t5.000000e-16\t4.000000e-16"));
        assert_eq!(find(&text, cell).unwrap(), (5e-16, 4e-16));
        assert!(find(&text, "BUFx2_ASAP7_75t_L").is_err());
        assert!(find(&text.replace("c_self_f", "c"), cell).is_err());
    }
}

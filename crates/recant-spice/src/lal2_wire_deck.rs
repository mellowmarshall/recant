//! The #16 bench deck with a 2LAL stage's wires (issue #17) and the stage
//! lag measured on it.
//!
//! [`wired`] renames each output node `x` inside the cell to its near end
//! `x_n`, puts the in-cell extracted capacitance there, and joins it to `x`
//! through the π-model output wire; the load stays at `x`. So every check
//! of the bench (swing, tracking, the margin) and the lag read the far end,
//! where the next stage sees the signal. Each rail the cell uses reaches it
//! through its share; the sources and the metered nodes stay in place.

use crate::clocks::{self, Timing};
use crate::energy::Table;
use crate::lal2_wire::StageLoad;
use crate::s2lal_bench::Deck;
use crate::s2lal_tran::col;

/// The near (cell) end of the wire of output node `x`.
pub fn near(x: &str) -> String {
    format!("{x}_n")
}

/// The cell-side node of rail `x`.
fn tap(x: &str) -> String {
    format!("{x}_w")
}

/// The deck `d` with the wires of `l` (see the module notes).
pub fn wired(d: &Deck, l: &StageLoad) -> Result<Deck, String> {
    let cell_text = d.netlist.text();
    let at = d
        .text
        .find(cell_text)
        .ok_or("the cell is not in the deck")?;
    let rails = &l.mapping.rails;
    let renamed: String = cell_text
        .lines()
        .map(|line| {
            let t: Vec<String> = line
                .split_whitespace()
                .map(|w| {
                    if rails.iter().any(|r| r == w) {
                        tap(w)
                    } else if d.loads.contains_key(w) {
                        near(w)
                    } else {
                        w.to_string()
                    }
                })
                .collect();
            t.join(" ") + "\n"
        })
        .collect();
    let mut wires = String::new();
    for (k, r) in rails.iter().enumerate() {
        wires += &l.rail.pi(&format!("r{k}"), r, &tap(r)).0;
    }
    let mut nodes = Vec::new();
    for x in d.loads.keys() {
        let (text, inner) = l.out.pi(x, &near(x), x);
        wires += &text;
        wires += &format!("Cn{x} {} 0 {:e}\n", near(x), l.cell_c);
        let mut all = vec![near(x)];
        all.extend(inner.into_iter().filter(|n| n != x));
        nodes.push((x.clone(), all));
    }
    let mut body = String::new();
    let mut seen = 0;
    for line in d.text[..at]
        .lines()
        .chain(d.text[at + cell_text.len()..].lines())
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            [c, x, "0", _] if d.loads.contains_key(*x) && *c == format!("C{x}") => {
                seen += 1;
                body += &format!("{line}\n");
            }
            [".nodeset", ..] => {
                let mut extra = Vec::new();
                for (x, ns) in &nodes {
                    let key = format!("v({x})=");
                    if let Some(v) = f.iter().find_map(|e| e.strip_prefix(&key)) {
                        extra.extend(ns.iter().map(|n| format!("v({n})={v}")));
                    }
                }
                body += &format!("{line} {}\n", extra.join(" "));
            }
            _ => body += &format!("{line}\n"),
        }
    }
    if seen != d.loads.len() {
        return Err(format!("{seen} of {} loads found", d.loads.len()));
    }
    let mut out = d.clone();
    out.text = format!("{renamed}{wires}{body}");
    Ok(out)
}

/// Mean delay at half swing from the stage's clock `φ̂` (its source node)
/// to each node of `outs` (crossings linearly interpolated between
/// samples), over the edges in `[t0, t1]` where the output follows within
/// one ramp, seconds; `None` without such an edge.
pub fn lag(
    tab: &Table,
    t: &Timing,
    outs: &[String],
    t0: f64,
    t1: f64,
) -> Result<Option<f64>, String> {
    let time = col(tab, "time")?;
    let half = 0.5 * t.vdd;
    let crossings = |v: &[f64]| -> Vec<(f64, bool)> {
        let mut out = Vec::new();
        for k in 1..time.len() {
            let (a, b) = (v[k - 1] - half, v[k] - half);
            if a * b < 0.0 || (b == 0.0 && a != 0.0) {
                let x = time[k - 1] + (time[k] - time[k - 1]) * a / (a - b);
                if (t0..=t1).contains(&x) {
                    out.push((x, b > a));
                }
            }
        }
        out
    };
    let clock = crossings(col(tab, &format!("v({})", clocks::hat(crate::s2lal::ACT)))?);
    let (mut sum, mut n) = (0.0, 0);
    for o in outs {
        for (x, up) in crossings(col(tab, &format!("v({o})"))?) {
            let before = clock
                .iter()
                .filter(|(c, u)| *u == up && *c <= x && x - *c < t.ramp)
                .map(|(c, _)| x - c)
                .fold(f64::INFINITY, f64::min);
            if before.is_finite() {
                sum += before;
                n += 1;
            }
        }
    }
    Ok((n > 0).then(|| sum / n as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Device, Pair};
    use crate::lal2::Family;
    use crate::lal2_wire::{Mapping, Quantile, stage_load, tests::rows};
    use crate::s2lal::Cell;
    use crate::s2lal_bench::{Setup, deck};
    use crate::s2lal_load::Fanout;
    use crate::wire::Rc;

    #[test]
    fn wired_deck() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let s = Setup {
            pair: Pair {
                nmos: d("nmos_lvt"),
                pmos: d("pmos_lvt"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: Family::Lal2,
        };
        let t = Timing::new(0.7, 1e-9);
        let d = deck(&s, Cell::Buffer, &t, false, false);
        let m = Mapping::of(Cell::Buffer).unwrap();
        let l = stage_load(&rows(), &m, Quantile::P90, &Rc::asap7(), 4.4e-16).unwrap();
        let w = wired(&d, &l).expect("wired");
        let text = &w.text;
        // the load stays at the far end, which keeps the output's name
        assert!(text.contains("Cq0h q0h 0 3e-16\n") && text.contains("Cq1h q1h 0 3e-16\n"));
        assert!(text.contains("Rwq0h_0 q0h_n q0h_p1 ") && text.contains("Rwq0h_3 q0h_p3 q0h "));
        assert!(text.contains("Cnq1h q1h_n 0 4.4e-16\n"));
        assert!(text.contains("Rwr1_0 ph1 ph1_w_p1 ") && text.contains("Rwr0_3 cl1_w_p3 cl1_w "));
        assert!(text.contains("Vph1 ph1 0 PWL("));
        // the cell drives the near end and taps the rails only through their shares
        let cell: Vec<&str> = text.lines().take_while(|l| !l.starts_with("Rw")).collect();
        assert!(cell.iter().any(|l| l.contains(" ph1_w ")));
        assert!(
            cell.iter()
                .any(|l| l.split_whitespace().any(|x| x == "q1h_n"))
        );
        let banned = ["ph1", "cl1", "q0h", "q1h"];
        assert!(
            !cell
                .iter()
                .any(|l| l.split_whitespace().any(|x| banned.contains(&x)))
        );
        assert!(text.contains("v(q0h_n)=0") && text.contains("v(q0h_p2)=0"));
        let mut broken = d.clone();
        broken.text = broken.text.replace("Cq1h q1h 0", "Cq1h q1h 1");
        assert!(wired(&broken, &l).is_err());
    }
}

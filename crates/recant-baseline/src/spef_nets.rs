//! Per-net figures of an OpenRCX SPEF (`PIN_CAP NONE`; issue #17): each
//! net's total wire capacitance (the `*D_NET` total: ground and coupling),
//! the coupling part of it, the sum of its resistors and its load pins (`*I … I`, and top-level
//! `*P … O` ports). [`crate::spef`] keeps the set totals of the energy
//! estimate; this reads every net for the wire statistics.

use std::collections::HashMap;

/// One net of a SPEF.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpefNet {
    /// Wire capacitance, farads.
    pub c: f64,
    /// Sum of the net's resistors, ohms.
    pub r: f64,
    /// The capacitors between this net and another (coupling), farads.
    pub cc: f64,
    /// Load pins.
    pub loads: usize,
}

fn unit(line: &str, key: &str, units: &[(&str, f64)]) -> Result<f64, String> {
    let f: Vec<&str> = line.trim_start_matches(key).split_whitespace().collect();
    let n: f64 = f
        .first()
        .and_then(|s| s.parse().ok())
        .ok_or(format!("{key} {line:?}"))?;
    let u = units
        .iter()
        .find(|(name, _)| f.get(1) == Some(name))
        .ok_or(format!("{key} unit in {line:?}"))?;
    Ok(n * u.1)
}

/// Every `*D_NET` of a SPEF text by net name (name-map indices resolved).
pub fn parse(spef: &str) -> Result<HashMap<String, SpefNet>, String> {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let (mut cu, mut ru) = (None, None);
    let mut out = HashMap::new();
    let mut cur: Option<(String, SpefNet)> = None;
    let mut section = "";
    for line in spef.lines() {
        let mut f = line.split_whitespace();
        let Some(head) = f.next() else { continue };
        match head {
            "*C_UNIT" => cu = Some(unit(line, "*C_UNIT", &[("PF", 1e-12), ("FF", 1e-15)])?),
            "*R_UNIT" => ru = Some(unit(line, "*R_UNIT", &[("OHM", 1.0), ("KOHM", 1e3)])?),
            "*D_NET" => {
                let id = f.next().ok_or("*D_NET without a name")?;
                let name = names.get(id).copied().unwrap_or(id).to_string();
                let c: f64 = f
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or(format!("bad line {line:?}"))?;
                let net = SpefNet {
                    c: c * cu.ok_or("*D_NET before *C_UNIT")?,
                    ..SpefNet::default()
                };
                cur = Some((name, net));
                section = "";
            }
            "*CONN" | "*CAP" | "*RES" => section = head,
            "*END" => {
                let (name, net) = cur.take().ok_or("*END outside a *D_NET")?;
                out.insert(name, net);
            }
            "*I" | "*P" if section == "*CONN" => {
                let dir = f.nth(1);
                let load = if head == "*I" { "I" } else { "O" };
                if dir == Some(load) {
                    cur.as_mut().ok_or("*CONN outside a *D_NET")?.1.loads += 1;
                }
            }
            _ if section == "*CAP" => {
                // `n node c` to ground, `n node other c` coupling
                let f: Vec<&str> = line.split_whitespace().collect();
                if f.len() == 4 {
                    let c: f64 = f[3]
                        .parse()
                        .map_err(|_| format!("bad capacitor {line:?}"))?;
                    cur.as_mut().ok_or("*CAP outside a *D_NET")?.1.cc +=
                        c * cu.ok_or("*CAP before *C_UNIT")?;
                }
            }
            _ if section == "*RES" => {
                let r: f64 = f
                    .nth(2)
                    .and_then(|s| s.parse().ok())
                    .ok_or(format!("bad resistor {line:?}"))?;
                cur.as_mut().ok_or("*RES outside a *D_NET")?.1.r +=
                    r * ru.ok_or("*RES before *R_UNIT")?;
            }
            h if h.starts_with('*') && cur.is_none() => {
                if let (Some(name), true) = (f.next(), h[1..].parse::<u64>().is_ok()) {
                    names.insert(h, name);
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return Err("no *D_NET".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A net of the Baseline A SPEF (Nov 3 gated run), with a port load added.
    const SPEF: &str = "*C_UNIT 1 PF\n*R_UNIT 1 OHM\n*NAME_MAP\n*200 alu_out\\[0\\]\n\n\
*D_NET *200 9.24986e-05\n*CONN\n*I *18735:D I *D DFFHQNx1_ASAP7_75t_R\n\
*I *11434:Y O *D AO21x1_ASAP7_75t_R\n*P out O\n*CAP\n1 *18735:D 1.03736e-05\n\
4 *18735:D *3195:10 9.67723e-06\n*RES\n1 *11434:Y *200:8 41.8876 \n\
2 *200:8 *18735:D 46.2265 \n*END\n";

    #[test]
    fn nets_of_a_spef() {
        let n = parse(SPEF).expect("parse");
        let a = n["alu_out\\[0\\]"];
        assert!((a.c - 9.24986e-17).abs() < 1e-28);
        assert!((a.r - 88.1141).abs() < 1e-9);
        assert!((a.cc - 9.67723e-18).abs() < 1e-29);
        assert_eq!(a.loads, 2);
        assert!(parse(&SPEF.replace("*C_UNIT 1 PF\n", "")).is_err());
        assert!(parse(&SPEF.replace("1 OHM", "1 MOHM")).is_err());
        assert!(parse(&SPEF.replace("46.2265", "x")).is_err());
        assert!(parse("*C_UNIT 1 PF\n").is_err());
    }
}

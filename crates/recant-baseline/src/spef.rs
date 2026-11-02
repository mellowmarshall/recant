//! A summary of the extracted parasitics (OpenRCX SPEF, `PIN_CAP NONE`):
//! wire capacitance and load pins of the data nets and of the clock
//! network, for the hand estimate of [`crate::energy`].

use std::collections::HashMap;

/// Wire capacitance (F) and load-pin count of a set of nets.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct NetSet {
    /// Nets.
    pub nets: u64,
    /// Total wire capacitance, farads.
    pub wire_cap: f64,
    /// Cell input pins the nets drive.
    pub loads: u64,
}

/// The data nets and the clock-network nets (`clk`, `clknet_*`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Parasitics {
    /// Data nets.
    pub data: NetSet,
    /// Clock-network nets.
    pub clock: NetSet,
}

fn cap_unit(spec: &str) -> Result<f64, String> {
    let f: Vec<&str> = spec.split_whitespace().collect();
    let n: f64 = f
        .first()
        .and_then(|s| s.parse().ok())
        .ok_or(format!("*C_UNIT {spec:?}"))?;
    let unit = match f.get(1).copied() {
        Some("PF") => 1e-12,
        Some("FF") => 1e-15,
        u => return Err(format!("*C_UNIT unit {u:?}")),
    };
    Ok(n * unit)
}

/// Summarize a SPEF text.
pub fn summarize(spef: &str) -> Result<Parasitics, String> {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut unit = None;
    let mut out = Parasitics::default();
    let mut current: Option<bool> = None; // Some(is_clock) inside a D_NET
    let mut in_conn = false;
    for line in spef.lines() {
        let mut f = line.split_whitespace();
        let Some(head) = f.next() else { continue };
        match head {
            "*C_UNIT" => unit = Some(cap_unit(line.trim_start_matches("*C_UNIT"))?),
            "*D_NET" => {
                let name = f.next().ok_or("*D_NET without a name")?;
                let name = names.get(name).copied().unwrap_or(name);
                let cap: f64 = f
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or(format!("bad line {line:?}"))?;
                let is_clock = name == "clk" || name.starts_with("clknet_");
                let set = if is_clock {
                    &mut out.clock
                } else {
                    &mut out.data
                };
                set.nets += 1;
                set.wire_cap += cap * unit.ok_or("*D_NET before *C_UNIT")?;
                current = Some(is_clock);
                in_conn = false;
            }
            "*CONN" => in_conn = true,
            "*CAP" | "*RES" | "*END" => in_conn = false,
            "*I" if in_conn => {
                if f.nth(1) == Some("I") {
                    match current {
                        Some(true) => out.clock.loads += 1,
                        Some(false) => out.data.loads += 1,
                        None => {}
                    }
                }
            }
            h if h.starts_with('*') && current.is_none() => {
                if let (Some(name), true) = (f.next(), h[1..].parse::<u64>().is_ok()) {
                    names.insert(h, name);
                }
            }
            _ => {}
        }
    }
    if out.data.nets == 0 {
        return Err("no *D_NET".into());
    }
    Ok(out)
}

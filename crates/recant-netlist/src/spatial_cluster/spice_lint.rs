use super::lint::bad;
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
struct Nodes<'a> {
    drivers: BTreeSet<&'a str>,
    loads: BTreeSet<&'a str>,
}

impl<'a> Nodes<'a> {
    fn drive(&mut self, pin: &'a str) -> Result<()> {
        if !self.drivers.insert(pin) {
            return Err(bad(&format!("multiple SPICE drivers at {pin}")));
        }
        Ok(())
    }

    fn pin(&mut self, pin: &'a str, output: bool) -> Result<()> {
        if output {
            self.drive(pin)
        } else {
            self.loads.insert(pin);
            Ok(())
        }
    }
}

fn output(name: &str, pin: &str) -> bool {
    if name == "cluster_hold" {
        pin == "q"
    } else if name.starts_with("lal2_") {
        matches!(pin, "qt" | "qf")
    } else if name.starts_with("recant_island_") {
        pin.starts_with('r') && pin.contains("_w")
            || pin.contains("_send_")
            || pin.contains("_unrecv_")
    } else if name.starts_with("recant_spatial_cluster_") {
        pin == "locked" || pin.starts_with('r') && pin.contains("_w") || pin.contains("_q_")
    } else {
        pin.starts_with("out_")
    }
}

fn statements(deck: &str) -> Result<Vec<String>> {
    let mut lines = Vec::<String>::new();
    for line in deck.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(more) = line.strip_prefix('+') {
            let last = lines.last_mut().ok_or_else(|| bad(line))?;
            last.push(' ');
            last.push_str(more);
        } else {
            lines.push(line.to_owned());
        }
    }
    Ok(lines)
}

pub(super) fn check(deck: &str) -> Result<()> {
    let lines = statements(deck)?;
    let mut models = BTreeMap::new();
    let mut current = None;
    let mut nodes = Nodes::default();
    let mut devices = BTreeSet::new();
    for line in &lines {
        let tokens = line.split_whitespace().collect::<Vec<_>>();
        match tokens.as_slice() {
            [".model", "cluster_sw", ..] if current.is_none() => {}
            [".subckt", name, ports @ ..] if current.is_none() && !ports.is_empty() => {
                if models.contains_key(name) {
                    return Err(bad(name));
                }
                nodes = Nodes::default();
                devices.clear();
                let mut seen = BTreeSet::new();
                let mut directions = Vec::new();
                for &p in ports {
                    if !seen.insert(p) {
                        return Err(bad(p));
                    }
                    let drives = output(name, p);
                    directions.push(drives);
                    nodes.pin(p, !drives)?;
                }
                current = Some((*name, directions));
            }
            [".ends", name] => {
                let (subckt, ports) = current.take().ok_or_else(|| bad(line))?;
                if subckt != *name {
                    return Err(bad(line));
                }
                if let Some(pin) = nodes.loads.difference(&nodes.drivers).next() {
                    return Err(bad(&format!("floating SPICE node {name}.{pin}")));
                }
                models.insert(subckt, ports);
            }
            [device, tail @ ..] if current.is_some() && devices.insert(*device) => {
                match (device.as_bytes()[0], tail) {
                    (b'X', [pins @ .., name]) => {
                        let directions = models.get(name).ok_or_else(|| bad(name))?;
                        if directions.len() != pins.len() {
                            return Err(bad(line));
                        }
                        for (&p, &dir) in pins.iter().zip(directions) {
                            nodes.pin(p, dir)?;
                        }
                    }
                    (b'R' | b'C', [a, b, value]) => {
                        let x = value.parse::<f64>().map_err(|_| bad(value))?;
                        if !x.is_finite() || x <= 0.0 || a == b {
                            return Err(bad(line));
                        }
                        nodes.loads.insert(a);
                        nodes.pin(b, device.starts_with('R') && *b != "vss")?;
                    }
                    (b'V', [a, b, "0"]) => {
                        let thru = device.starts_with("V_thru");
                        nodes.pin(a, !thru)?;
                        nodes.pin(b, thru)?;
                    }
                    (b'B', [q, "vss", expr @ ..]) if !expr.is_empty() => {
                        nodes.drive(q)?;
                        nodes.loads.insert("vss");
                        for arg in line.split("V(").skip(1) {
                            let (p, _) = arg.split_once(",vss)").ok_or_else(|| bad(line))?;
                            nodes.loads.insert(p);
                        }
                    }
                    (b'S', [d, q, en, "vss", "cluster_sw"]) => {
                        nodes.loads.extend([*d, *en, "vss"]);
                        nodes.drive(q)?;
                    }
                    (b'E', [q, "vss", d, "vss", "1"]) => {
                        nodes.loads.extend([*d, "vss"]);
                        nodes.drive(q)?;
                    }
                    _ => return Err(bad(line)),
                }
            }
            _ => return Err(bad(line)),
        }
    }
    if current.is_some() || models.is_empty() {
        return Err(bad("missing .ends or empty deck"));
    }
    Ok(())
}

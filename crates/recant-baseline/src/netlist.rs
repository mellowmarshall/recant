//! The clock network of a post-route netlist (OpenROAD `write_verilog`).
//!
//! Every flop's clock pin is traced back, through the clock buffers and
//! inverters clock-tree synthesis inserted, to the `clk` port. A flop is
//! gated when the trace passes an integrated clock-gating cell (its
//! `GCLK` output) on the way. The nets on all traces, from `clk` to the
//! flop clock pins and through the gates, are the clock network: the VCD
//! toggle counts ([`crate::vcd`]) and the parasitics summary
//! ([`crate::spef`]) keep them apart from the data nets. Net names are
//! compared in [`canonical`] form, the same in Verilog, VCD and SPEF.

use std::collections::{HashMap, HashSet};

/// The clock port.
pub const CLOCK_PORT: &str = "clk";

/// A net name without its escapes: Verilog writes `\a[1] `, Icarus's VCD
/// `\a[1]` and SPEF `a\[1\]`; all three are `a[1]`.
pub fn canonical(name: &str) -> String {
    name.trim().chars().filter(|&c| c != '\\').collect()
}

/// One cell instance: type, name and `(pin, net)` connections.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    /// Cell type.
    pub cell: String,
    /// Instance name.
    pub name: String,
    /// Pin connections, nets in [`canonical`] form.
    pub pins: Vec<(String, String)>,
}

impl Instance {
    fn net(&self, pin: &str) -> Option<&str> {
        self.pins
            .iter()
            .find(|(p, _)| p == pin)
            .map(|(_, n)| n.as_str())
    }
}

/// A Verilog identifier at the start of `s` (an escaped one runs to the
/// next white space) and the rest.
fn ident(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let end = if s.starts_with('\\') {
        s.find(char::is_whitespace).unwrap_or(s.len())
    } else {
        s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(s.len())
    };
    (end > 0).then(|| s.split_at(end))
}

/// The pin connections `.P(net), ...` of an instance's port list.
fn connections(mut s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    while let Some(k) = s.find('.') {
        let (pin, rest) = ident(&s[k + 1..]).ok_or(format!("pin name in {s:?}"))?;
        let rest = rest.trim_start().strip_prefix('(').ok_or("( after pin")?;
        let rest = rest.trim_start();
        // an escaped net name may hold ')': it ends at white space
        let (net, rest) = match ident(rest) {
            Some((n, r)) if n.starts_with('\\') => (n, r),
            _ => rest.split_at(rest.find(')').ok_or("unclosed pin connection")?),
        };
        let rest = rest.trim_start().strip_prefix(')').ok_or(") after net")?;
        out.push((pin.to_string(), canonical(net)));
        s = rest;
    }
    Ok(out)
}

/// The cell instances of a flat netlist.
pub fn instances(verilog: &str) -> Result<Vec<Instance>, String> {
    let mut out = Vec::new();
    for stmt in verilog.split(';') {
        // comments do not occur in OpenROAD's netlist; drop a line comment anyway
        let stmt: String = stmt
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join(" ");
        let Some((cell, rest)) = ident(&stmt) else {
            continue;
        };
        if matches!(
            cell,
            "module" | "endmodule" | "input" | "output" | "inout" | "wire" | "assign"
        ) {
            continue;
        }
        let Some((name, rest)) = ident(rest) else {
            continue;
        };
        let Some(ports) = rest.trim_start().strip_prefix('(') else {
            continue;
        };
        out.push(Instance {
            cell: cell.to_string(),
            name: canonical(name),
            pins: connections(ports)?,
        });
    }
    Ok(out)
}

/// The clock network of a netlist.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ClockTree {
    /// The clock-network nets, [`canonical`].
    pub nets: HashSet<String>,
    /// Flops (cells whose type starts with `DFF`).
    pub flops: u64,
    /// Flops behind a clock gate.
    pub gated_flops: u64,
    /// Clock-gating cells (type starting with `ICG`).
    pub gates: u64,
    /// The clock gates that drive flops, most flops first.
    pub per_gate: Vec<Gate>,
    /// Outputs of buffers, inverters and gates driven from the clock
    /// network that lead to no flop (the trace does not reach them, so
    /// they count as data nets), in netlist order.
    pub off_path: Vec<String>,
}

/// One clock gate and the flops behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    /// Instance name.
    pub name: String,
    /// Its gated clock (`GCLK` net), [`canonical`].
    pub gclk: String,
    /// Flops behind it.
    pub flops: u64,
}

fn is_buffer(cell: &str) -> bool {
    ["BUF", "INV", "CKINV", "HB"]
        .iter()
        .any(|p| cell.starts_with(p))
}

impl ClockTree {
    /// Trace the clock pins of `verilog`'s flops; a trace that meets a
    /// cell other than a buffer, an inverter or a clock gate is an error.
    pub fn trace(verilog: &str) -> Result<Self, String> {
        let cells = instances(verilog)?;
        // net -> the cell driving it from a Y (buffer, inverter) or GCLK pin
        let mut driver: HashMap<&str, &Instance> = HashMap::new();
        for c in &cells {
            for (pin, net) in &c.pins {
                if pin == "Y" || pin == "GCLK" {
                    driver.insert(net, c);
                }
            }
        }
        let by_name: HashMap<&str, &Instance> =
            cells.iter().map(|c| (c.name.as_str(), c)).collect();
        let mut tree = ClockTree::default();
        // net -> the clock gate above it (its name), once traced
        let mut gate_of: HashMap<String, Option<String>> = HashMap::new();
        let mut per_gate: HashMap<&str, u64> = HashMap::new();
        for c in &cells {
            if c.cell.starts_with("ICG") {
                tree.gates += 1;
            }
            if !c.cell.starts_with("DFF") {
                continue;
            }
            tree.flops += 1;
            let clk = c.net("CLK").ok_or(format!("flop {} has no CLK", c.name))?;
            let gate = trace_net(clk, &driver, &mut gate_of, &mut tree.nets, 0)?;
            if let Some(g) = gate {
                tree.gated_flops += 1;
                let gclk = by_name
                    .get(g.as_str())
                    .and_then(|c| c.net("GCLK"))
                    .ok_or(format!("gate {g} has no GCLK"))?;
                *per_gate.entry(gclk).or_default() += 1;
            }
        }
        for c in &cells {
            let (input, output) = if c.cell.starts_with("ICG") {
                (c.net("CLK"), c.net("GCLK"))
            } else if is_buffer(&c.cell) {
                (c.net("A"), c.net("Y"))
            } else {
                continue;
            };
            if let (Some(i), Some(o)) = (input, output)
                && tree.nets.contains(i)
                && !tree.nets.contains(o)
                && !o.is_empty()
            {
                tree.off_path.push(o.to_string());
            }
            if let (Some(o), true) = (output, c.cell.starts_with("ICG"))
                && let Some(&flops) = per_gate.get(o)
            {
                tree.per_gate.push(Gate {
                    name: c.name.clone(),
                    gclk: o.to_string(),
                    flops,
                });
            }
        }
        tree.per_gate
            .sort_by(|a, b| b.flops.cmp(&a.flops).then_with(|| a.name.cmp(&b.name)));
        Ok(tree)
    }

    /// Whether `name` (any escaping) is a clock-network net.
    pub fn is_clock(&self, name: &str) -> bool {
        self.nets.contains(&canonical(name))
    }
}

/// Follow `net` up to the clock port; the nearest clock gate on the way,
/// if any. Every net passed is added to `nets`.
fn trace_net(
    net: &str,
    driver: &HashMap<&str, &Instance>,
    gate_of: &mut HashMap<String, Option<String>>,
    nets: &mut HashSet<String>,
    gates_above: usize,
) -> Result<Option<String>, String> {
    if gates_above > 64 {
        return Err(format!("clock trace from {net} passes more than 64 gates"));
    }
    let mut path = Vec::new();
    let mut n = net.to_string();
    let found = loop {
        if let Some(g) = gate_of.get(&n) {
            break g.clone();
        }
        nets.insert(n.clone());
        path.push(n.clone());
        if n == CLOCK_PORT {
            break None;
        }
        let d = driver.get(n.as_str()).ok_or(format!(
            "clock net {n} has no buffer, inverter or gate driver"
        ))?;
        if d.cell.starts_with("ICG") {
            // the gate's own clock is traced (and its nets kept) separately
            let up = d.net("CLK").ok_or(format!("gate {} has no CLK", d.name))?;
            trace_net(up, driver, gate_of, nets, gates_above + 1)?;
            break Some(d.name.clone());
        }
        if !is_buffer(&d.cell) {
            return Err(format!(
                "clock net {n} is driven by {} ({})",
                d.name, d.cell
            ));
        }
        n = d
            .net("A")
            .ok_or(format!("buffer {} has no A", d.name))?
            .to_string();
        if path.len() > 10_000 {
            return Err(format!("clock trace from {net} does not end"));
        }
    };
    for p in path {
        gate_of.insert(p, found.clone());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traces_through_buffers_and_gates() {
        let v = r"module top (clk, d);
 input clk;
 wire \n[1] ;
 BUFx4_ASAP7_75t_R clkbuf_0_clk (.A(clk),
    .Y(clknet_0_clk));
 ICGx1_ASAP7_75t_R \g$1  (.CLK(clknet_0_clk),
    .ENA(en),
    .GCLK(\n[1] ),
    .SE(lo));
 DFFHQNx1_ASAP7_75t_R f1 (.CLK(\n[1] ),
    .D(d),
    .QN(q1));
 DFFHQNx1_ASAP7_75t_R f2 (.CLK(clknet_0_clk),
    .D(d),
    .QN(q2));
 DFFHQNx1_ASAP7_75t_R f3 (.CLK(\n[1] ),
    .D(d),
    .QN(q3));
endmodule
";
        let t = ClockTree::trace(v).unwrap();
        assert_eq!((t.flops, t.gated_flops, t.gates), (3, 2, 1));
        assert_eq!(
            t.per_gate,
            [Gate {
                name: "g$1".into(),
                gclk: "n[1]".into(),
                flops: 2
            }]
        );
        assert!(t.off_path.is_empty());
        let mut nets: Vec<&str> = t.nets.iter().map(String::as_str).collect();
        nets.sort_unstable();
        assert_eq!(nets, ["clk", "clknet_0_clk", "n[1]"]);
        assert!(t.is_clock("n\\[1\\]") && !t.is_clock("en"));
        // a flop clocked from logic is an error
        let bad = "NAND2x1_ASAP7_75t_R u (.A(a), .B(b), .Y(c));\nDFFHQNx1_ASAP7_75t_R f (.CLK(c), .D(d), .QN(q));";
        assert!(ClockTree::trace(bad).unwrap_err().contains("driven by u"));
    }
}

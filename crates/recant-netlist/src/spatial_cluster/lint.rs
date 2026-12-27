use super::*;
use std::collections::BTreeSet;

pub(super) fn bad(what: &str) -> Error {
    Error::Structure(what.into())
}

impl SpatialCluster {
    /// Check the emitted Verilog dialect. Resolve every named pin and
    /// driver, then check the bindings and equations against the compiled
    /// design to reject legal-width permutations and altered leaf logic.
    pub fn lint_verilog(&self, rtl: &str) -> Result<()> {
        let mut modules = BTreeMap::new();
        let mut current = None;
        for line in rtl.lines().map(str::trim) {
            if line.is_empty()
                || line.starts_with("/*") && line.ends_with("*/")
                || line.starts_with("`default_nettype ")
            {
                continue;
            }
            if let Some(header) = line.strip_prefix("module ") {
                if current.is_some() {
                    return Err(bad("nested module"));
                }
                current = Some(header.to_owned());
            } else if line == "endmodule" {
                let text = current.take().ok_or_else(|| bad("extra endmodule"))?;
                let (name, unit) = parse(&text)?;
                if modules.insert(name, unit).is_some() {
                    return Err(bad("duplicate module"));
                }
            } else {
                let src = current.as_mut().ok_or_else(|| bad("outside module"))?;
                src.push('\n');
                src.push_str(line);
            }
        }
        if current.is_some() || !modules.contains_key(&self.module_name()) {
            return Err(bad("missing module or endmodule"));
        }
        for (name, unit) in &modules {
            if let Some(suffix) = name.strip_prefix("recant_spsc_bridge_") {
                let link = self
                    .links
                    .values()
                    .find(|l| l.spec.name == suffix)
                    .ok_or_else(|| bad(name))?;
                let trusted = crate::spatial_bridge::emit_bridge_verilog(&link.spec)
                    .map_err(Error::Bridge)?;
                let (_, reference) = parse(
                    trusted
                        .split_once("module ")
                        .ok_or_else(|| bad(name))?
                        .1
                        .trim_end_matches('\n')
                        .trim_end_matches("endmodule"),
                )?;
                if unit != &reference {
                    return Err(bad("altered SPSC module"));
                }
            } else {
                unit.check(&modules)?;
            }
        }
        if rtl
            .split_whitespace()
            .ne(self.verilog()?.split_whitespace())
        {
            return Err(bad("Verilog differs from compiled connections or logic"));
        }
        Ok(())
    }

    /// Check named subcircuit boundaries, node drivers, pin arities and
    /// finite positive physical elements, then verify topology and values.
    pub fn lint_spice(&self, deck: &str) -> Result<()> {
        spice_lint::check(deck)?;
        if deck.split_whitespace().ne(self.spice()?.split_whitespace()) {
            return Err(bad("SPICE differs from compiled topology or model"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pin {
    width: usize,
    output: bool,
}

#[derive(PartialEq, Eq)]
struct Unit {
    pins: BTreeMap<String, Pin>,
    lines: Vec<String>,
}

fn declaration(s: &str) -> Result<(&str, usize)> {
    let s = s.trim();
    if let Some(bus) = s.strip_prefix('[') {
        let (range, net) = bus.split_once(']').ok_or_else(|| bad(s))?;
        let high = range.strip_suffix(":0").ok_or_else(|| bad(s))?;
        Ok((
            net.trim(),
            high.parse::<usize>()
                .ok()
                .and_then(|x| x.checked_add(1))
                .ok_or_else(|| bad(s))?,
        ))
    } else {
        Ok((s, 1))
    }
}

fn parse(text: &str) -> Result<(String, Unit)> {
    let (header, body) = text
        .split_once(");")
        .ok_or_else(|| bad("missing port list"))?;
    let (name, ports) = header.split_once('(').ok_or_else(|| bad(header))?;
    let mut pins = BTreeMap::new();
    let mut last = None;
    for port in ports.split(',').map(str::trim) {
        let (pin, spec) = if let Some(rest) = port
            .strip_prefix("input ")
            .or_else(|| port.strip_prefix("output "))
        {
            let (pin, width) = declaration(rest.strip_prefix("reg ").unwrap_or(rest))?;
            (
                pin,
                Pin {
                    width,
                    output: port.starts_with("output "),
                },
            )
        } else {
            (port, last.ok_or_else(|| bad(port))?)
        };
        if !crate::verilog::is_verilog_ident(pin) || pins.insert(pin.into(), spec).is_some() {
            return Err(bad(port));
        }
        last = Some(spec);
    }
    Ok((
        name.trim().into(),
        Unit {
            pins,
            lines: body
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        },
    ))
}

#[derive(Default)]
struct Nets<'a> {
    widths: BTreeMap<&'a str, usize>,
    driven: BTreeSet<&'a str>,
}

impl<'a> Nets<'a> {
    fn declare(&mut self, name: &'a str, width: usize) -> Result<()> {
        if !crate::verilog::is_verilog_ident(name) || self.widths.insert(name, width).is_some() {
            return Err(bad(name));
        }
        Ok(())
    }

    fn drive(&mut self, name: &'a str) -> Result<()> {
        if !self.widths.contains_key(name) || !self.driven.insert(name) {
            return Err(bad(&format!("unknown or multiply driven {name}")));
        }
        Ok(())
    }

    fn width(&self, net: &str) -> Result<usize> {
        if let Some((name, sub)) = net.split_once('[') {
            let bit = sub
                .strip_suffix(']')
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| bad(net))?;
            if bit >= *self.widths.get(name).ok_or_else(|| bad(net))? {
                return Err(bad(net));
            }
            Ok(1)
        } else {
            self.widths.get(net).copied().ok_or_else(|| bad(net))
        }
    }

    fn instance(&mut self, unit: &Unit, pins: &'a str) -> Result<()> {
        let mut seen = BTreeSet::new();
        for pin in pins.split(',').map(str::trim) {
            let (port, net) = pin
                .strip_prefix('.')
                .and_then(|p| p.strip_suffix(')'))
                .and_then(|p| p.split_once('('))
                .ok_or_else(|| bad(pin))?;
            let spec = unit.pins.get(port).ok_or_else(|| bad(pin))?;
            if !seen.insert(port) || self.width(net)? != spec.width {
                return Err(bad(pin));
            }
            if spec.output {
                self.drive(net)?;
            }
        }
        if seen.len() != unit.pins.len() {
            return Err(bad("unconnected port"));
        }
        Ok(())
    }
}

impl Unit {
    fn check(&self, modules: &BTreeMap<String, Unit>) -> Result<()> {
        let mut nets = Nets::default();
        for (pin, spec) in &self.pins {
            nets.declare(pin, spec.width)?;
            if !spec.output {
                nets.drive(pin)?;
            }
        }
        let mut instances = BTreeSet::new();
        for line in &self.lines {
            let s = line.strip_suffix(';').ok_or_else(|| bad(line))?;
            if let Some(rest) = s.strip_prefix("wire ").or_else(|| s.strip_prefix("reg ")) {
                let (name, width) = declaration(rest)?;
                nets.declare(name, width)?;
            } else if let Some(rest) = s
                .strip_prefix("assign ")
                .or_else(|| s.strip_prefix("always @(posedge clk) "))
            {
                let (name, expr) = rest
                    .split_once(" = ")
                    .or_else(|| rest.split_once(" <= "))
                    .ok_or_else(|| bad(line))?;
                nets.drive(name)?;
                for token in
                    expr.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '\'')
                {
                    if !token.is_empty()
                        && !token.as_bytes()[0].is_ascii_digit()
                        && !nets.widths.contains_key(token)
                    {
                        return Err(bad(token));
                    }
                }
            } else {
                let (kind, rest) = s.split_once(' ').ok_or_else(|| bad(line))?;
                let (name, pins) = rest
                    .strip_suffix(')')
                    .and_then(|s| s.split_once('('))
                    .ok_or_else(|| bad(line))?;
                if !instances.insert(name) {
                    return Err(bad(name));
                }
                nets.instance(modules.get(kind).ok_or_else(|| bad(kind))?, pins)?;
            }
        }
        for name in nets.widths.keys() {
            if !nets.driven.contains(name) {
                return Err(bad(&format!("floating {name}")));
            }
        }
        Ok(())
    }
}

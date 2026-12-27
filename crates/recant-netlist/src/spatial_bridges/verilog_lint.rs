use super::{BridgeBundle, BridgeError::Structure, BridgeSpec, Result, verilog};
use std::collections::{BTreeMap, BTreeSet};

fn width(range: &str, prefix: &str, suffix: &str) -> Result<usize> {
    range
        .strip_prefix(prefix)
        .and_then(|x| x.strip_suffix(suffix))
        .and_then(|x| x.parse::<usize>().ok())
        .filter(|&n| n < 256)
        .map(|n| n + 1)
        .ok_or(Structure("range"))
}

fn ports(header: &str, s: BridgeSpec) -> Result<()> {
    let ports = header
        .strip_prefix(&format!("module {}(", s.name()))
        .ok_or(Structure("module"))?;
    let mut seen = BTreeSet::new();
    for port in ports.split(',') {
        let fields = port.split_whitespace().collect::<Vec<_>>();
        let (name, bits) = match fields.as_slice() {
            ["output", "reg", "locked"] => ("locked", 1),
            ["output" | "input", name] => (*name, 1),
            ["output" | "input", range, name] => (*name, width(range, "[", ":0]")?),
            _ => return Err(Structure("port declaration")),
        };
        let expected = if matches!(name, "d_t" | "d_f" | "q_t" | "q_f") {
            s.word_bits
        } else {
            1
        };
        if bits != expected || !seen.insert(name) {
            return Err(Structure("port width or duplicate"));
        }
    }
    if seen.len() != 21 {
        return Err(Structure("port count"));
    }
    Ok(())
}

fn state(body: &str) -> Result<usize> {
    let mut registers = BTreeSet::from(["locked"]);
    let mut count = 1;
    for line in body.lines().map(str::trim) {
        if let Some(reg) = line.strip_prefix("reg ") {
            let fields = reg
                .trim_end_matches(';')
                .split_whitespace()
                .collect::<Vec<_>>();
            let (name, bits) = match fields.as_slice() {
                [name] => (*name, 1),
                [bus, name] => (*name, width(bus, "[", ":0]")?),
                [bus, name, array] => (*name, width(bus, "[", ":0]")? * width(array, "[0:", "]")?),
                _ => return Err(Structure("register declaration")),
            };
            if !registers.insert(name) {
                return Err(Structure("duplicate register"));
            }
            count += bits;
        }
    }
    let mut reset = BTreeSet::new();
    let mut branch = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with("if (rst ||") && line.ends_with("begin") {
            branch = true;
        } else if line.starts_with("end") {
            branch = false;
        }
        if let Some((lhs, rhs)) = line.split_once(" <= ")
            && (rhs.starts_with("rst ? 0 : ")
                || (branch || lhs.starts_with("if (rst) ")) && rhs == "0;")
            && let Some(name) = lhs.split_whitespace().last()
        {
            reset.insert(name.split('[').next().unwrap());
        }
    }
    if reset != registers {
        return Err(Structure("missing synchronous reset"));
    }
    Ok(count)
}

fn feedback(body: &str) -> Result<()> {
    let mut deps = BTreeMap::<&str, Vec<&str>>::new();
    for line in body.lines().map(str::trim) {
        if let Some(rest) = line
            .strip_prefix("wire ")
            .or_else(|| line.strip_prefix("assign "))
            && let Some((lhs, rhs)) = rest.split_once(" = ")
        {
            let name = lhs
                .split_whitespace()
                .last()
                .ok_or(Structure("assignment"))?;
            if name == "locked" {
                return Err(Structure("combinational lock"));
            }
            deps.entry(name.split('[').next().unwrap())
                .or_default()
                .extend(
                    rhs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .filter(|x| !x.is_empty()),
                );
        }
    }
    let mut stack = vec!["bad"];
    let mut visited = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if visited.insert(name)
            && let Some(inputs) = deps.get(name)
        {
            for &input in inputs {
                if input == "bad" {
                    return Err(Structure("combinational feedback"));
                }
                stack.push(input);
            }
        }
    }
    Ok(())
}

pub(super) fn check(b: &BridgeBundle) -> Result<()> {
    let rtl = &b.verilog;
    if rtl.matches("module ").count() != 1 || rtl.matches("endmodule").count() != 1 {
        return Err(Structure("module balance"));
    }
    let module = rtl
        .strip_prefix("`default_nettype none\n")
        .and_then(|x| x.strip_suffix("endmodule\n`default_nettype wire\n"))
        .ok_or(Structure("module boundaries"))?;
    let (header, body) = module.split_once(");").ok_or(Structure("ports"))?;
    ports(header, b.spec)?;
    if state(body)? != b.counts.flip_flops {
        return Err(Structure("flip-flop count"));
    }
    feedback(body)?;
    if !body.contains("wire commit_now = commit_req && accepted && !bad;")
        || *rtl != verilog::emit(b.spec)
    {
        return Err(Structure("Verilog binding or equation"));
    }
    Ok(())
}

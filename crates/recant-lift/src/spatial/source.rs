use super::LiftedPipeline;
use recant_mir::spatial::{ChannelOp::*, RegionId, RegionProgram, SpatialProgram, SpatialTopology};
use recant_mir::target::TargetArch;
use std::collections::BTreeSet;
use std::fmt::Write;

fn domain(arch: TargetArch) -> &'static str {
    match arch {
        TargetArch::PisaT => "pisa",
        TargetArch::Adiabatic2Lal => "2lal",
        TargetArch::OpticalMzi => "optical",
        TargetArch::NativeHost => "native",
    }
}

impl LiftedPipeline {
    /// Canonical Edition 2028 source. Each endpoint has one procedure, even
    /// for a burst spanning several firings. Local work between transfers
    /// can run together since only FIFO moves order different regions.
    pub fn source(&self) -> String {
        emit(&self.program, &self.schedule)
    }
}

pub(crate) fn emit(program: &SpatialProgram, schedule: &[RegionId]) -> String {
    let topology = &program.topology;
    let mut out = String::from("edition \"2028\";\n");
    let calls: Vec<_> = program
        .regions
        .iter()
        .map(|region| emit_region(&mut out, topology, region))
        .collect();
    out.push('\n');
    for ch in &topology.channels {
        let _ = writeln!(
            out,
            "channel {}: Stream<u{}, {}> from {} to {} via {};",
            ch.name,
            ch.word_bits,
            ch.capacity,
            topology.regions[ch.src.0 as usize].name,
            topology.regions[ch.dst.0 as usize].name,
            ch.link.name()
        );
    }
    if program.regions.iter().any(|r| r.allows_horizon) {
        out.push_str("\nfn main() needs(Horizon) {\n");
    } else {
        out.push_str("\nfn main() {\n");
    }
    let mut pcs = vec![0; calls.len()];
    for id in schedule {
        let i = id.0 as usize;
        if let Some(call) = &calls[i][pcs[i]] {
            let _ = writeln!(out, "  cant {}::{call}();", topology.regions[i].name);
        }
        pcs[i] += 1;
    }
    out.push_str("}\n");
    out
}

fn emit_region(
    out: &mut String,
    topology: &SpatialTopology,
    body: &RegionProgram,
) -> Vec<Option<String>> {
    let spec = &topology.regions[body.region.0 as usize];
    let _ = writeln!(out, "\nregion {} at {} {{", spec.name, domain(spec.arch));
    let mut widths = vec![32; spec.local_words];
    for &op in &body.ops {
        if let Send { channel, reg } | Recv { channel, reg } = op {
            widths[reg] = topology.channels[channel.0 as usize].word_bits;
        }
    }
    for (i, bits) in widths.iter().enumerate() {
        let _ = writeln!(out, "  r{i}: u{bits};");
    }
    let mut calls = vec![None; body.ops.len()];
    let mut declared = BTreeSet::new();
    let mut pc = 0;
    while pc < body.ops.len() {
        let op = body.ops[pc];
        if let Commit { channel } = op {
            let name = format!("flush{}", channel.0);
            if declared.insert(channel) {
                let stream = &topology.channels[channel.0 as usize].name;
                let _ = writeln!(
                    out,
                    "\n  fn {name}() needs(Horizon) {{\n    commit {stream};\n  }}"
                );
            }
            calls[pc] = Some(name);
            pc += 1;
            continue;
        }
        if let Send { channel, reg } | Recv { channel, reg } = op {
            let name = format!("transfer{}", channel.0);
            if declared.insert(channel) {
                let verb = if matches!(op, Send { .. }) {
                    "send"
                } else {
                    "recv"
                };
                let stream = &topology.channels[channel.0 as usize].name;
                let _ = writeln!(
                    out,
                    "\n  fn {name}() {{\n    {verb} {stream}, r{reg};\n  }}"
                );
            }
            calls[pc] = Some(name);
            pc += 1;
            continue;
        }
        let name = format!("step{pc}");
        let _ = writeln!(out, "\n  fn {name}() {{");
        for &gate in &body.ops[pc..] {
            match gate {
                AddImm { reg, imm } => {
                    let _ = writeln!(out, "    r{reg} += {imm};");
                }
                RotlImm { reg, bits } => {
                    let _ = writeln!(out, "    r{reg} rotl= {};", bits % 32);
                }
                XorReg { dst, src } => {
                    let _ = write!(out, "    r{dst} ^= r{src}");
                    if widths[dst] != widths[src] {
                        let _ = write!(out, " as u{}", widths[dst]);
                    }
                    out.push_str(";\n");
                }
                Send { .. } | Recv { .. } | Commit { .. } => break,
                _ => unreachable!("forward scalar lift"),
            }
            pc += 1;
        }
        calls[pc - 1] = Some(name);
        out.push_str("  }\n");
    }
    out.push_str("}\n");
    calls
}

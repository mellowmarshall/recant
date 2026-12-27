use super::*;
use crate::adiabatic_sim::DualRailVal;
use recant_mir::spatial::SpatialState;
use std::fmt::Write;

fn rails(bits: &[DualRailVal]) -> String {
    let mut value = String::new();
    for q in [true, false] {
        for b in bits.iter().rev() {
            let high = if q { b.q } else { b.qb };
            value.push(if high { '1' } else { '0' });
        }
    }
    format!("{}'b{value}", value.len())
}

fn check(out: &mut String, actual: &str, expected: &str, kind: &str) {
    let _ = writeln!(
        out,
        "    if ({actual} !== {expected}) $fatal(1, \"{kind} mismatch at cycle %d\", cycle);"
    );
}

fn snapshot(out: &mut String, sim: &ClusterSim<'_>) {
    let flags = format!(
        "4'b0{}{}{}",
        u8::from(sim.locked().is_some()),
        u8::from(sim.pc == sim.cluster.steps.len() && sim.stage == 0),
        u8::from(sim.pc == 0 && sim.stage == 0)
    );
    check(
        out,
        "{dut.fault, dut.locked, dut.done, dut.at_start}",
        &flags,
        "control",
    );
    check(out, "dut.pc", &sim.pc.to_string(), "pc");
    check(out, "dut.stage", &sim.stage.to_string(), "stage");
    for (&id, regs) in &sim.registers {
        for (i, word) in regs.iter().enumerate() {
            let name = reg_name(id, i);
            check(
                out,
                &format!("{{dut.{name}_t, dut.{name}_f}}"),
                &rails(word),
                "register",
            );
        }
    }
    for (&id, ring) in &sim.rings {
        let fifo = format!("dut.fifo_c{}", id.0);
        for (name, n) in [
            ("head", ring.head),
            ("tail", ring.tail),
            ("count", ring.count),
        ] {
            check(out, &format!("{fifo}.{name}"), &n.to_string(), "ring");
        }
        for (i, bits) in ring.slots.iter().enumerate() {
            check(
                out,
                &format!("{{{fifo}.slot_t[{i}], {fifo}.slot_c[{i}]}}"),
                &rails(bits),
                "slot",
            );
        }
    }
}

fn pulse(out: &mut String, sim: &ClusterSim<'_>) {
    out.push_str("    clk = 1; #1; cycle = cycle + 1;\n");
    snapshot(out, sim);
    out.push_str("    clk = 0; #1;\n");
}

impl SpatialCluster {
    /// Emit a deterministic self-checking bench. Compile alongside the
    /// cluster RTL. Every edge checks registers, ring pointers and slots.
    pub fn testbench(&self, initial: &SpatialState) -> Result<String> {
        let mut sim = ClusterSim::new(self, initial)?;
        let mut out =
            String::from("module cluster_tb;\n  reg clk, rst, reverse;\n  integer cycle;\n");
        let _ = write!(
            out,
            "  {} dut(.clk(clk), .rst(rst), .reverse(reverse)",
            self.module_name()
        );
        for (&id, regs) in &initial.registers {
            for (reg, &word) in regs.iter().enumerate() {
                let name = reg_name(id, reg);
                let _ = write!(
                    out,
                    ", .init_{name}_t(32'h{word:08x}), .init_{name}_f(32'h{:08x})",
                    !word
                );
            }
        }
        out.push_str(");\n  initial begin\n    cycle = 0; clk = 0; rst = 1; reverse = 0; #1;\n");
        pulse(&mut out, &sim);
        out.push_str("    rst = 0; #1;\n");
        for reverse in [false, true] {
            if reverse {
                out.push_str("    reverse = 1; #1;\n");
                if sim.locked().is_some() {
                    pulse(&mut out, &sim);
                    break;
                }
            }
            while if reverse {
                sim.pc != 0
            } else {
                sim.pc < self.steps.len()
            } {
                let step = &self.steps[sim.pc - usize::from(reverse)];
                let action = if reverse {
                    step.backward.as_ref().ok_or(Error::Bridge("no inverse"))?
                } else {
                    &step.forward
                };
                if let Action::Move {
                    channel,
                    slot,
                    port,
                    ..
                } = action
                {
                    let c = &self.links[channel].spec.name;
                    check(&mut out, &format!("dut.{c}_accepted"), "1'b1", "transfer");
                    check(
                        &mut out,
                        &format!("dut.{c}_{}", port.name()),
                        "1'b1",
                        "request",
                    );
                    if !port.pushes() {
                        check(
                            &mut out,
                            &format!("{{dut.{c}_q_t, dut.{c}_q_f}}"),
                            &rails(&sim.rings[channel].slots[*slot]),
                            "output",
                        );
                    }
                }
                sim.tick(reverse)?;
                pulse(&mut out, &sim);
            }
        }
        out.push_str("    $display(\"PASS\"); $finish(0);\n  end\nendmodule\n");
        Ok(out)
    }
}

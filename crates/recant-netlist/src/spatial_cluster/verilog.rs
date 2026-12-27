use super::*;
use crate::physical_spec::PhysicalTargetSpec;
use crate::spatial_bridge::emit_bridge_verilog;
use std::fmt::Write;

#[derive(Default)]
struct Module {
    ports: Vec<String>,
    body: String,
}

pub(super) fn bus(width: usize) -> String {
    if width == 1 {
        String::new()
    } else {
        format!("[{}:0] ", width - 1)
    }
}

impl Module {
    fn port(&mut self, kind: &str, width: usize, name: &str) {
        self.ports.push(format!("{kind} {}{name}", bus(width)));
    }

    fn wire(&mut self, width: usize, name: &str) {
        let _ = writeln!(self.body, "  wire {}{name};", bus(width));
    }

    fn assign(&mut self, name: &str, rhs: &str) {
        let _ = writeln!(self.body, "  assign {name} = {rhs};");
    }

    fn latch(&mut self, name: &str, rhs: &str) {
        let _ = writeln!(self.body, "  always @(posedge clk) {name} <= {rhs};");
    }

    fn emit(self, out: &mut String, name: &str) {
        let _ = writeln!(
            out,
            "module {name}(\n  {}\n);\n{}endmodule",
            self.ports.join(",\n  "),
            self.body
        );
    }

    fn instance(&mut self, name: &str, instance: &str, ports: &[String]) {
        let _ = writeln!(self.body, "  {name} {instance}({});", ports.join(", "));
    }
}

fn disjunction(terms: &[String]) -> String {
    if terms.is_empty() {
        "1'b0".into()
    } else {
        terms.join(" || ")
    }
}

impl SpatialCluster {
    /// Emit standalone Verilog-2001. Reset is synchronous. The two register
    /// buses per word are true and false, matching the bridge t and c pins.
    pub fn verilog(&self) -> Result<String> {
        let mut out = format!(
            "/* {} four-phase 2LAL */\n`default_nettype none\n",
            PhysicalTargetSpec::PROVENANCE
        );
        cells::library(&mut out);
        let mut top = Module::default();
        for port in ["clk", "rst", "reverse"] {
            top.port("input", 1, port);
        }
        for port in ["locked", "fault"] {
            top.port("output reg", 1, port);
        }
        for port in ["done", "at_start"] {
            top.port("output", 1, port);
        }
        top.body
            .push_str("  reg [31:0] pc;\n  reg [31:0] stage;\n  reg direction;\n");
        for wire in [
            "back",
            "active",
            "retire",
            "last_stage",
            "bad",
            "invalid",
            "commit_now",
        ] {
            top.wire(1, wire);
        }
        let mut ends = Vec::new();
        let mut invalid = Vec::new();
        let mut errors = Vec::new();
        let mut commits = Vec::new();
        for (owner, key, action) in self.actions() {
            top.wire(1, &key);
            let back = key.starts_with('b');
            let pc = key[1..].parse::<usize>().unwrap() + usize::from(back);
            let dir = if back { "back" } else { "!back" };
            top.assign(&key, &format!("active && {dir} && pc == {pc}"));
            ends.push(format!("({key} && stage == {})", action.depth()));
            if let Action::Move {
                channel,
                reg: Some(reg),
                port,
                ..
            } = action
            {
                let r = reg_name(owner, *reg);
                let bits = self.links[channel].spec.word_bits;
                if !port.pushes() {
                    invalid.push(format!("({key} && |{r}_t)"));
                } else if bits < 32 {
                    invalid.push(format!("({key} && |{r}_t[31:{bits}])"));
                }
            }
        }
        for link in self.links.values() {
            let s = &link.spec;
            out.push_str(&emit_bridge_verilog(s).map_err(Error::Bridge)?);
            let c = &s.name;
            if s.allow_commit_horizon {
                commits.push(format!("({c}_commit && {c}_accepted && !bad)"));
            }
            self.bridge(&mut top, link);
            errors.push(format!("({c}_request && !{c}_accepted)"));
            errors.push(format!("({c}_read && !(&({c}_q_t ^ {c}_q_f)))"));
        }
        for r in self.islands.values() {
            let island = self.island(r);
            let fault = format!("r{}_bad", r.id.0);
            top.wire(1, &fault);
            invalid.push(fault);
            let module = format!("recant_island_{}", r.id.0);
            let mut ports = Vec::new();
            for decl in &island.ports {
                let pin = decl.split_whitespace().last().unwrap();
                ports.push(format!(".{pin}({pin})"));
            }
            for reg in 0..r.local_words {
                let w = reg_name(r.id, reg);
                for rail in ["t", "f"] {
                    top.port("input", 32, &format!("init_{w}_{rail}"));
                    top.port("output", 32, &format!("{w}_{rail}"));
                }
                invalid.push(format!("!(&({w}_t ^ {w}_f))"));
            }
            island.emit(&mut out, &module);
            top.instance(&module, &format!("island_{}", r.id.0), &ports);
        }
        top.assign("invalid", &disjunction(&invalid));
        errors.push("invalid".into());
        top.assign("bad", &disjunction(&errors));
        top.assign("commit_now", &disjunction(&commits));
        top.assign("last_stage", &disjunction(&ends));
        top.assign("back", "stage == 0 ? reverse : direction");
        top.assign("done", &format!("pc == {} && stage == 0", self.steps.len()));
        top.assign("at_start", "pc == 0 && stage == 0");
        top.assign(
            "active",
            "!rst && !fault && (back ? (!locked && pc != 0) : !done)",
        );
        top.assign("retire", "last_stage && !bad");
        top.latch("locked", "rst ? 0 : locked || commit_now");
        top.latch("fault", "rst ? 0 : fault || bad");
        top.latch("direction", "rst ? 0 : back");
        top.latch("pc", "rst ? 0 : retire ? (back ? pc - 1 : pc + 1) : pc");
        top.latch(
            "stage",
            "rst || retire ? 0 : active && !bad ? stage + 1 : stage",
        );
        top.emit(&mut out, &self.module_name());
        out.push_str("`default_nettype wire\n");
        Ok(out)
    }

    fn bridge(&self, top: &mut Module, link: &Link) {
        let s = &link.spec;
        let c = &s.name;
        let mut ports = vec![".clk(clk)".into(), ".rst(rst)".into()];
        for port in [
            Port::Send,
            Port::Recv,
            Port::Unsend,
            Port::Unrecv,
            Port::Commit,
        ] {
            if port == Port::Commit && !s.allow_commit_horizon {
                continue;
            }
            let keys = self
                .actions()
                .filter_map(|(_, key, a)| match a {
                    Action::Move {
                        channel, port: p, ..
                    } if *channel == link.channel.id && *p == port => Some(key),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let pin = port.name();
            let net = format!("{c}_{pin}");
            if port == Port::Commit {
                top.port("output", 1, &net);
            } else {
                top.wire(1, &net);
            }
            top.assign(&net, &format!("!invalid && ({})", disjunction(&keys)));
            ports.push(format!(".{pin}_en({net})"));
        }
        let commit = if s.allow_commit_horizon {
            format!(" || {c}_commit")
        } else {
            String::new()
        };
        top.wire(1, &format!("{c}_read"));
        top.assign(
            &format!("{c}_read"),
            &format!("{c}_recv || {c}_unsend{commit}"),
        );
        top.wire(1, &format!("{c}_request"));
        top.assign(
            &format!("{c}_request"),
            &format!("{c}_send || {c}_unrecv || {c}_read"),
        );
        for pin in [
            "can_send",
            "can_recv",
            "can_unsend",
            "can_unrecv",
            "accepted",
        ] {
            top.wire(1, &format!("{c}_{pin}"));
            ports.push(format!(".{pin}({c}_{pin})"));
        }
        for (rail, pin) in [("t", "t"), ("f", "c")] {
            for p in ["send", "unrecv", "d"] {
                top.wire(s.word_bits, &format!("{c}_{p}_{rail}"));
            }
            let q = format!("{c}_q_{rail}");
            if s.allow_commit_horizon {
                top.port("output", s.word_bits, &q);
            } else {
                top.wire(s.word_bits, &q);
            }
            top.assign(
                &format!("{c}_d_{rail}"),
                &format!("back ? {c}_unrecv_{rail} : {c}_send_{rail}"),
            );
            ports.push(format!(".d_{pin}({c}_d_{rail})"));
            ports.push(format!(".q_{pin}({q})"));
        }
        top.instance(
            &format!("recant_spsc_bridge_{c}"),
            &format!("fifo_{c}"),
            &ports,
        );
    }

    fn island(&self, r: &RegionSpec) -> Module {
        let mut m = Module::default();
        for p in ["clk", "rst", "retire"] {
            m.port("input", 1, p);
        }
        m.port("input", 32, "stage");
        let mut faults = Vec::new();
        let mut writes = BTreeMap::<String, String>::new();
        for (_, key, action) in self.actions().filter(|(id, ..)| *id == r.id) {
            m.port("input", 1, &key);
            let mut select = |net: String, rhs: String| {
                let dst = writes.entry(net).or_default();
                let _ = write!(dst, "{key} ? {rhs} : ");
            };
            match action {
                Action::Compute { regs, net } => {
                    cells::datapath(&mut m.body, r.id, &key, regs, net, &mut faults);
                    for (j, &reg) in regs.iter().enumerate() {
                        for rail in ["t", "f"] {
                            select(
                                format!("{}_{rail}", reg_name(r.id, reg)),
                                format!("{key}_w{j}_{rail}"),
                            );
                        }
                    }
                }
                Action::Move {
                    channel,
                    reg: Some(reg),
                    port,
                    ..
                } => {
                    let spec = &self.links[channel].spec;
                    let c = &spec.name;
                    let w = reg_name(r.id, *reg);
                    for (rail, zero) in [("t", "32'b0"), ("f", "32'hffffffff")] {
                        let value = if port.pushes() {
                            let source = if spec.word_bits == 32 {
                                format!("{w}_{rail}")
                            } else {
                                format!("{w}_{rail}[{}:0]", spec.word_bits - 1)
                            };
                            select(format!("{c}_{}_{rail}", port.name()), source);
                            zero.to_owned()
                        } else {
                            let q = format!("{c}_q_{rail}");
                            let high = 32 - spec.word_bits;
                            if high == 0 {
                                q
                            } else {
                                let pad = if rail == "t" { '0' } else { '1' };
                                format!("{{{{{high}{{1'b{pad}}}}}, {q}}}")
                            }
                        };
                        select(format!("{w}_{rail}"), value);
                    }
                }
                Action::Move { reg: None, .. } => {}
            }
        }
        for link in self.links.values() {
            let ch = &link.channel;
            if ch.src != r.id && ch.dst != r.id {
                continue;
            }
            let p = if ch.src == r.id { "send" } else { "unrecv" };
            let c = &link.spec.name;
            for rail in ["t", "f"] {
                let net = format!("{c}_{p}_{rail}");
                m.port("input", link.spec.word_bits, &format!("{c}_q_{rail}"));
                m.port("output", link.spec.word_bits, &net);
                m.assign(
                    &net,
                    &format!(
                        "{}{}'b0",
                        writes.remove(&net).unwrap_or_default(),
                        link.spec.word_bits
                    ),
                );
            }
        }
        for reg in 0..r.local_words {
            for rail in ["t", "f"] {
                let w = format!("{}_{rail}", reg_name(r.id, reg));
                m.port("input", 32, &format!("init_{w}"));
                m.port("output reg", 32, &w);
                let mux = writes.remove(&w).unwrap_or_default();
                m.latch(&w, &format!("rst ? init_{w} : retire ? ({mux}{w}) : {w}"));
            }
        }
        let fault = format!("r{}_bad", r.id.0);
        m.port("output", 1, &fault);
        m.assign(&fault, &disjunction(&faults));
        m
    }
}

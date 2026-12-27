use super::*;
use crate::adiabatic::AdiabaticCellKind as Kind;
use crate::physical_spec::PhysicalTargetSpec;
use crate::spatial_bridge::{BridgePhysical, emit_bridge_spice};
use std::fmt::Write;

const SUPPLY: &str = "phi0 phi1 phi2 phi3 vdd vss";
const CONTROL: &str = "rst sample store";
const STORAGE: &str = ".model cluster_sw SW(Ron=10 Roff=1e15 Vt=0.5 Vh=0.01)
.subckt cluster_hold d q sample store vss
S_in d master sample vss cluster_sw
C_master master vss 2e-15
R_master master vss 1e12
E_hold drive vss master vss 1
S_out drive q store vss cluster_sw
C_q q vss 2e-15
R_q q vss 1e12
.ends cluster_hold
";

fn library(out: &mut String) {
    out.push_str(STORAGE);
    for k in cells::KINDS {
        let name = cells::name(k);
        let _ = writeln!(
            out,
            ".subckt {name} {} qt qf phi vdd vss",
            cells::inputs(k).join(" ")
        );
        let and = "V(at,vss)*V(bt,vss)";
        let or = "1-(1-V(af,vss))*(1-V(bf,vss))";
        let (t, f) = match k {
            Kind::Buffer => ("V(at,vss)", "V(af,vss)"),
            Kind::Inv => ("V(af,vss)", "V(at,vss)"),
            Kind::AndOr => (and, or),
            Kind::NandNor => (or, and),
            Kind::XorXnor => (
                "V(at,vss)*V(bf,vss)+V(af,vss)*V(bt,vss)",
                "V(at,vss)*V(bt,vss)+V(af,vss)*V(bf,vss)",
            ),
            Kind::Mux2 => (
                "V(at,vss)*V(bt,vss)+V(af,vss)*V(ct,vss)",
                "V(at,vss)*V(bf,vss)+V(af,vss)*V(cf,vss)",
            ),
            Kind::Fredkin => unreachable!(),
        };
        for (r, expr) in [("t", t), ("f", f)] {
            let _ = writeln!(out, "B_{r} d{r} vss V=V(vdd,vss)*({expr})");
            let _ = writeln!(out, "S_{r} d{r} q{r} phi vss cluster_sw");
            let _ = writeln!(out, "C_{r} q{r} vss 2e-15\nR_{r} q{r} vss 1e12");
        }
        let _ = writeln!(out, ".ends {name}");
    }
}

fn voltage(pin: &str) -> String {
    format!("V({pin},vss)")
}

fn mux(terms: &[(String, String)], default: &str) -> String {
    let mut expr = String::new();
    for (key, source) in terms {
        let _ = write!(expr, "(V({key},vss)>0.5) ? {} : ", voltage(source));
    }
    expr.push_str(&voltage(default));
    expr
}

fn hold(out: &mut String, q: &str, init: &str, expr: &str) {
    let _ = writeln!(
        out,
        "B_d_{q} d_{q} vss V=(V(rst,vss)>0.5) ? {} : ({expr})",
        voltage(init)
    );
    let _ = writeln!(out, "X_hold_{q} d_{q} {q} sample store vss cluster_hold");
}

fn word(name: &str, n: usize) -> impl Iterator<Item = String> + '_ {
    (0..n).flat_map(move |i| ["t", "f"].map(|r| format!("{name}_{i}_{r}")))
}

fn pins(out: &mut String, list: &[String], suffix: &str) {
    for chunk in list.chunks(8) {
        let _ = write!(out, "\n+ {}", chunk.join(" "));
    }
    let _ = writeln!(out, "{suffix}");
}

type Choices = BTreeMap<String, Vec<(String, String)>>;

impl SpatialCluster {
    /// A hierarchical, 1 V switched behavioral deck. Drive the one-hot
    /// instruction pins f0, f1, ... (or req_b in reverse order) from the RTL
    /// sequencer. Hold each through its phase sequence and pulse sample,
    /// then store, without overlap at retirement. Pulse both in sequence
    /// under rst to initialize. RC loads use the bridge library presets.
    pub fn spice(&self) -> Result<String> {
        let mut out = format!(
            "* {} 2LAL clocked datapath, 1 V\n* External one-hot selects, sample then store at retirement\n",
            PhysicalTargetSpec::PROVENANCE
        );
        library(&mut out);
        for (_, _, a) in self.actions() {
            if let Action::Compute { net, .. } = a {
                out.push_str(&crate::adiabatic_emit::to_spice(net));
            }
        }
        let mut ports = Vec::new();
        let mut body = String::new();
        for (_, key, _) in self.actions() {
            if key.starts_with('b') {
                let _ = writeln!(
                    body,
                    "B_enable_{key} {key} vss V=(V(locked,vss)>0.5) ? 0 : V(req_{key},vss)"
                );
                ports.push(format!("req_{key}"));
            } else {
                ports.push(key);
            }
        }
        for r in self.islands.values() {
            let locals = self.spice_island(&mut out, r);
            let _ = write!(body, "X_island_{} {SUPPLY} {CONTROL}", r.id.0);
            pins(&mut body, &locals, &format!(" recant_island_{}", r.id.0));
            for reg in 0..r.local_words {
                let w = reg_name(r.id, reg);
                ports.extend(word(&format!("init_{w}"), 32));
                ports.extend(word(&w, 32));
            }
        }
        let mut commits = Vec::new();
        for link in self.links.values() {
            let spec = &link.spec;
            let c = &spec.name;
            let n = spec.word_bits;
            out.push_str(
                &emit_bridge_spice(spec, BridgePhysical::new(spec.link)).map_err(Error::Bridge)?,
            );
            let mut bridge = Vec::new();
            let mut select = vec![Vec::new(); spec.capacity];
            let mut read = vec![Vec::new(); spec.capacity];
            let mut unrecv = Vec::new();
            for (_, key, a) in self.actions() {
                if let Action::Move {
                    channel,
                    slot,
                    port,
                    ..
                } = a
                    && *channel == link.channel.id
                {
                    if *port == Port::Unrecv {
                        unrecv.push(voltage(&key));
                    }
                    if *port == Port::Commit {
                        commits.push(voltage(&key));
                    }
                    if port.pushes() {
                        select[*slot].push(key);
                    } else {
                        read[*slot].push(key);
                    }
                }
            }
            let back = sum(&unrecv);
            for i in 0..n {
                for pair in ["d", "rc"] {
                    for rail in ["t", "f"] {
                        bridge.push(format!("{c}_{pair}_{i}_{rail}"));
                    }
                }
                for rail in ["t", "f"] {
                    let bit = format!("{i}_{rail}");
                    let d = format!("{c}_d_{bit}");
                    let rc = format!("{c}_rc_{bit}");
                    let _ = writeln!(
                        body,
                        "B_{d} {d} vss V=({back}>0.5) ? V({c}_unrecv_{bit},vss) : V({c}_send_{bit},vss)"
                    );
                    let mut outputs = Vec::new();
                    for slot in 0..spec.capacity {
                        let q = format!("{c}_s{slot}_{bit}");
                        let mut writes = Vec::new();
                        for key in &select[slot] {
                            writes.push((key.clone(), rc.clone()));
                        }
                        for key in &read[slot] {
                            writes.push((key.clone(), "vss".into()));
                            outputs.push((key.clone(), q.clone()));
                        }
                        hold(&mut body, &q, "vss", &mux(&writes, &q));
                    }
                    let q = format!("{c}_q_{bit}");
                    let _ = writeln!(body, "B_{q} {q} vss V={}", mux(&outputs, "vss"));
                    if spec.allow_commit_horizon {
                        ports.push(q);
                    }
                }
            }
            let _ = write!(body, "X_link_{c} vss");
            pins(&mut body, &bridge, &format!(" recant_bridge_{c}"));
        }
        hold(
            &mut body,
            "locked",
            "vss",
            &format!("({}>0.5) ? V(vdd,vss) : V(locked,vss)", sum(&commits)),
        );
        let name = self.module_name();
        let _ = write!(out, ".subckt {name} {SUPPLY} {CONTROL} locked");
        pins(&mut out, &ports, "");
        out.push_str(&body);
        let _ = writeln!(out, ".ends {name}");
        Ok(out)
    }

    fn spice_island(&self, out: &mut String, r: &RegionSpec) -> Vec<String> {
        let name = format!("recant_island_{}", r.id.0);
        let mut ports = Vec::new();
        let mut body = String::new();
        let mut writes = Choices::new();
        for (_, key, a) in self.actions().filter(|(id, ..)| *id == r.id) {
            ports.push(key.clone());
            match a {
                Action::Compute { regs, net } => {
                    let mut args = Vec::new();
                    let mut outputs = Vec::new();
                    for &reg in regs {
                        for q in word(&reg_name(r.id, reg), 32) {
                            let d = format!("{key}_{q}");
                            args.push(q.clone());
                            outputs.push(d.clone());
                            writes.entry(q).or_default().push((key.clone(), d));
                        }
                    }
                    args.extend(outputs);
                    let _ = write!(body, "X_{key} {SUPPLY}");
                    pins(&mut body, &args, &format!(" {}", net.name));
                }
                Action::Move {
                    channel,
                    reg: Some(reg),
                    port,
                    ..
                } => {
                    let spec = &self.links[channel].spec;
                    let c = &spec.name;
                    let src = reg_name(r.id, *reg);
                    for i in 0..32 {
                        for (rail, zero) in [("t", "vss"), ("f", "vdd")] {
                            let bit = format!("{i}_{rail}");
                            let q = format!("{src}_{bit}");
                            if port.pushes() && i < spec.word_bits {
                                let d = format!("{c}_{}_{bit}", port.name());
                                writes.entry(d).or_default().push((key.clone(), q.clone()));
                            }
                            let input = if port.pushes() || i >= spec.word_bits {
                                zero.into()
                            } else {
                                format!("{c}_q_{bit}")
                            };
                            writes.entry(q).or_default().push((key.clone(), input));
                        }
                    }
                }
                Action::Move { reg: None, .. } => {}
            }
        }
        for reg in 0..r.local_words {
            for q in word(&reg_name(r.id, reg), 32) {
                let init = format!("init_{q}");
                let expr = mux(&writes.remove(&q).unwrap_or_default(), &q);
                hold(&mut body, &q, &init, &expr);
                ports.extend([init, q]);
            }
        }
        for link in self.links.values() {
            let ch = &link.channel;
            if ch.src != r.id && ch.dst != r.id {
                continue;
            }
            let c = &link.spec.name;
            let p = if ch.src == r.id { "send" } else { "unrecv" };
            ports.extend(word(&format!("{c}_q"), link.spec.word_bits));
            for d in word(&format!("{c}_{p}"), link.spec.word_bits) {
                let expr = mux(&writes.remove(&d).unwrap_or_default(), "vss");
                let _ = writeln!(body, "B_{d} {d} vss V={expr}");
                ports.push(d);
            }
        }
        let _ = write!(out, ".subckt {name} {SUPPLY} {CONTROL}");
        pins(out, &ports, "");
        out.push_str(&body);
        let _ = writeln!(out, ".ends {name}");
        ports
    }
}

fn sum(values: &[String]) -> String {
    if values.is_empty() {
        "0".into()
    } else {
        format!("({})", values.join("+"))
    }
}

//! Turn the spatial_map partition into region-owned procedures. Each
//! endpoint has one owner, even when a tensor needs many FIFO bursts.

use super::{Config, Graph, Model, Program};
use crate::spatial_map::Arch;
use recant_mir::spatial::SpatialProgram;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Default)]
pub(crate) struct Island {
    pub(crate) state: String,
    pub(crate) functions: String,
    pub(crate) symbols: BTreeSet<String>,
    pub(crate) scalar_words: usize,
    staging: usize,
}

impl Island {
    pub fn scalar(&mut self, name: &str) {
        self.scalar_words += 1;
        self.symbols.insert(name.into());
        let _ = writeln!(self.state, "    {name}: u32");
    }

    pub fn tensor(&mut self, prefix: &str, n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                let name = format!("{prefix}{i}");
                self.scalar(&name);
                name
            })
            .collect()
    }

    pub fn function(&mut self, name: &str, body: &str) {
        self.symbols.insert(name.into());
        let _ = writeln!(self.functions, "\n    fn {name}() {{");
        for line in body.lines() {
            let _ = writeln!(self.functions, "        {line}");
        }
        self.functions.push_str("    }\n");
    }

    /// Each port trades scalars with an initially empty local array.
    /// A region reuses that array only after a whole route has returned.
    pub(crate) fn port(&mut self, edge: &str, places: &[String], sending: bool) {
        let n = places.len();
        let action = if sending { "push" } else { "pull" };
        if n == 1 {
            let op = if sending { "send" } else { "recv" };
            self.function(
                &format!("{action}_{edge}"),
                &format!("{op} {edge}, {}", places[0]),
            );
            return;
        }
        self.staging = self.staging.max(n);
        let mut exchange = String::new();
        for (i, v) in places.iter().enumerate() {
            let _ = writeln!(exchange, "{v} <=> buffer[{i}]");
        }
        let mut finish = format!("cursor -= {n}");
        let transfer = if sending {
            self.function(&format!("pack_{edge}"), &exchange);
            format!("payload <=> buffer[cursor]\nsend {edge}, payload")
        } else {
            let _ = write!(finish, "\n{exchange}");
            format!("recv {edge}, payload\npayload <=> buffer[cursor]")
        };
        self.function(
            &format!("{action}_{edge}"),
            &format!("{transfer}\ncursor += 1"),
        );
        self.function(&format!("finish_{edge}"), &finish);
    }

    pub(crate) fn render(mut self, out: &mut String, name: &str, arch: Arch) {
        let _ = writeln!(out, "\nregion {name} at {} {{", arch.name());
        if self.staging > 0 {
            self.scalar("payload");
            self.scalar("cursor");
            let _ = writeln!(self.state, "    buffer: [u32; {}]", self.staging);
        }
        out.push_str(&self.state);
        out.push_str(&self.functions);
        out.push_str("}\n");
    }
}

pub(crate) trait Builder {
    fn island(&mut self, name: &str) -> &mut Island;
    fn parameter(&mut self, edge: &str, value: u32) -> Result<(), String>;
    fn route(&mut self, edge: &str, from: &[String], to: &[String]) -> Result<(), String>;
    fn functions(&mut self) -> &mut String;
    fn main(&mut self) -> &mut String;
}

pub(super) struct Circuit {
    plan: SpatialProgram,
    targets: Vec<Arch>,
    config: Config,
    islands: BTreeMap<String, Island>,
    wired: BTreeSet<String>,
    pub functions: String,
    pub main: String,
}

const HORIZON: &str = " needs(Horizon)";

impl Circuit {
    pub fn new(graph: Graph, config: Config) -> Result<Self, String> {
        let (stages, mut plan) = graph.partition()?;
        for channel in &mut plan.topology.channels {
            channel.word_bits = 32;
        }
        let storage = plan.topology.channels.len().saturating_mul(config.capacity);
        if config.capacity == 0 || storage > crate::emit::MAX_ROM_WORDS {
            return Err("invalid FIFO capacity or excessive channel storage".into());
        }
        let targets = stages
            .iter()
            .map(|stage| stage.placement(config.mapping))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            plan,
            targets,
            config,
            islands: BTreeMap::new(),
            wired: BTreeSet::new(),
            functions: String::new(),
            main: String::new(),
        })
    }
}

impl Builder for Circuit {
    fn functions(&mut self) -> &mut String {
        &mut self.functions
    }
    fn main(&mut self) -> &mut String {
        &mut self.main
    }

    fn island(&mut self, name: &str) -> &mut Island {
        self.islands.entry(name.to_owned()).or_default()
    }

    /// Use the controller's one-word schedule to supply a kernel parameter.
    /// The inverse route recovers the parameter after its last use.
    fn parameter(&mut self, edge: &str, value: u32) -> Result<(), String> {
        let ch = self
            .plan
            .topology
            .channels
            .iter()
            .find(|c| c.name == edge)
            .ok_or("unknown control edge")?;
        let dst = self.plan.topology.regions[ch.dst.0 as usize].name.clone();
        let bank = self.island("WeightController");
        let key = format!("param_{edge}");
        bank.scalar(&key);
        bank.function(&format!("load_{edge}"), &format!("{key} ^= {value}"));
        self.island(&dst).scalar("parameter");
        self.route(edge, &[key], &["parameter".into()])?;
        let _ = writeln!(
            self.functions,
            "\nfn supply_{edge}() {{\n    cant WeightController::load_{edge}()\n    cant route_{edge}()\n}}"
        );
        Ok(())
    }

    /// One complete transfer, with consecutive sends bounded by the
    /// physical capacity, including a possible final short burst.
    /// The plan's capacity is the logical tensor width. Config selects
    /// the smaller or larger physical ring used in the emitted source.
    fn route(&mut self, edge: &str, from: &[String], to: &[String]) -> Result<(), String> {
        let ch = self
            .plan
            .topology
            .channels
            .iter()
            .find(|c| c.name == edge)
            .ok_or_else(|| format!("unknown edge {edge}"))?;
        let n = ch.capacity;
        let dst = self.plan.topology.regions[ch.dst.0 as usize].name.clone();
        let commit = dst == "Output" && self.config.commit;
        let received = if commit { 0 } else { n };
        if n != from.len() || received != to.len() || !self.wired.insert(edge.into()) {
            return Err(format!("wrong width or duplicate route for {edge}"));
        }
        let src = self.plan.topology.regions[ch.src.0 as usize].name.clone();
        self.island(&src).port(edge, from, true);
        if commit {
            let _ = writeln!(
                self.island(&dst).functions,
                "    fn pull_{edge}(){HORIZON} {{ commit {edge} }}"
            );
        } else {
            self.island(&dst).port(edge, to, false);
        }
        schedule(
            &mut self.functions,
            edge,
            &src,
            &dst,
            n,
            self.config.capacity,
            commit,
        );
        Ok(())
    }
}

pub(crate) fn schedule(
    out: &mut String,
    edge: &str,
    src: &str,
    dst: &str,
    n: usize,
    depth: usize,
    commit: bool,
) {
    let effect = if commit {
        " needs(Memory, Horizon)"
    } else {
        ""
    };
    let _ = writeln!(out, "\nfn route_{edge}(){effect} {{");
    if n > 1 {
        let _ = writeln!(out, "    cant {src}::pack_{edge}()");
    }
    for (count, width) in [(n / depth, depth), (1, n % depth)] {
        if width == 0 || count == 0 {
            continue;
        }
        let indent = if count > 1 {
            let _ = writeln!(out, "    for batch in 0..{count} {{");
            "        "
        } else {
            "    "
        };
        for (owner, op) in [(&src, "push"), (&dst, "pull")] {
            let call = format!("cant {owner}::{op}_{edge}()");
            if width == 1 {
                let _ = writeln!(out, "{indent}{call}");
            } else {
                let _ = writeln!(out, "{indent}for lane in 0..{width} {{ {call} }}");
            }
        }
        if count > 1 {
            out.push_str("    }\n");
        }
    }
    if n > 1 {
        let _ = writeln!(out, "    cant {src}::finish_{edge}()");
        if !commit {
            let _ = writeln!(out, "    cant {dst}::finish_{edge}()");
        }
    }
    out.push_str("}\n");
}

impl Circuit {
    pub fn finish(
        mut self,
        model: Model<'_>,
        inputs: usize,
        outputs: usize,
    ) -> Result<Program<'_>, String> {
        let terminal = self
            .plan
            .topology
            .channels
            .last()
            .ok_or("no terminal edge")?
            .name
            .clone();
        let from = (0..outputs).map(|i| format!("x{i}")).collect::<Vec<_>>();
        let to = if self.config.commit {
            Vec::new()
        } else {
            self.island("Output").tensor("y", outputs)
        };
        self.route(&terminal, &from, &to)?;
        let _ = writeln!(self.main, "    cant route_{terminal}()");
        let mut source = String::from("edition \"2028\"\n");
        for (r, arch) in self.plan.topology.regions.iter().zip(self.targets) {
            self.islands
                .remove(&r.name)
                .ok_or("missing island")?
                .render(&mut source, &r.name, arch);
        }
        if !self.islands.is_empty() || self.wired.len() != self.plan.topology.channels.len() {
            return Err("incomplete spatial mapping".into());
        }
        source.push('\n');
        for ch in &self.plan.topology.channels {
            let src = &self.plan.topology.regions[ch.src.0 as usize].name;
            let dst = &self.plan.topology.regions[ch.dst.0 as usize].name;
            let _ = writeln!(
                source,
                "channel {}: Stream<u32, {}> from {src} to {dst} via {}",
                ch.name,
                self.config.capacity,
                ch.link.name()
            );
        }
        source.push_str(&self.functions);
        let effect = if self.config.commit {
            " needs(Memory, Horizon)"
        } else {
            ""
        };
        let _ = writeln!(source, "\nfn main(){effect} {{\n{}}}", self.main);
        Program::lower(source, model, self.config, &self.plan, inputs, outputs)
    }
}

use super::{Policy, Program};
use crate::graph::Net;
use crate::rev_transformer::{self, RevTransformer};
use crate::spatial_emit::{
    circuit::{Builder, Island},
    tcn, transformer,
};
use crate::spatial_map::{self, Mapping};
use crate::tcn::{TcnStreamSpec, eval_tcn_reference};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Kernel cost measured before adding transport or its scratch space.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stage {
    /// Stable kernel label.
    pub name: String,
    /// Executed R-MIR instructions and block ends in kernel procedures,
    /// including uncomputation, for the calibration input.
    pub ops: u64,
    /// Explicitly owned u32 scalars and table words.
    pub state_words: usize,
}

/// One directed tensor dependency. Indices refer to Graph::stages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Edge {
    /// Tensor label.
    pub name: String,
    /// Producer stage.
    pub src: usize,
    /// Consumer stage.
    pub dst: usize,
    /// Number of tensor elements.
    pub words: usize,
    /// Logical precision of each element.
    pub word_bits: u16,
}

impl Edge {
    pub(super) fn bits(&self) -> u64 {
        self.words as u64 * u64::from(self.word_bits)
    }
}

/// A graph can be supplied in any order. Stage indices break topological ties.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Graph {
    /// Compute vertices.
    pub stages: Vec<Stage>,
    /// Activation tensors, including skip connections.
    pub edges: Vec<Edge>,
}

pub(super) enum Reference<'a> {
    Tcn(&'a TcnStreamSpec),
    Transformer(&'a RevTransformer),
    Qdq(Net),
}

/// A validated network with the original reference and reusable kernel bodies.
pub struct Network<'a> {
    pub(super) kernels: Kernels,
    pub(super) graph: Graph,
    pub(super) model: Reference<'a>,
    pub(super) inputs: usize,
    pub(super) outputs: usize,
}

pub(super) struct Route {
    pub src: String,
    pub dst: String,
    pub bits: u16,
    pub from: Vec<String>,
    pub to: Vec<String>,
}

#[derive(Default)]
pub(super) struct Kernels {
    pub names: Vec<String>,
    pub sites: BTreeMap<String, Island>,
    pub rom: BTreeMap<String, Vec<u32>>,
    pub routes: BTreeMap<String, Route>,
    pub functions: String,
    pub main: String,
}

impl Kernels {
    fn from_mapping(mapping: spatial_map::Graph) -> Result<Self, String> {
        use spatial_map::Stage::*;
        let (roles, plan) = mapping.partition()?;
        let regions = &plan.topology.regions;
        let mut kernels = Self::default();
        for (role, region) in roles.iter().zip(regions) {
            if !matches!(role, Input | WeightController | Output | Watcher) {
                kernels.names.push(region.name.clone());
            }
        }
        if roles.contains(&Watcher) {
            kernels.names.push("EnumWatcher".into());
        }
        for edge in plan.topology.channels {
            let dst = &regions[edge.dst.0 as usize].name;
            if dst != "Output" {
                let src = &regions[edge.src.0 as usize].name;
                kernels.connect(&edge.name, src, dst, edge.word_bits);
            }
        }
        Ok(kernels)
    }

    pub fn connect(&mut self, name: &str, src: &str, dst: &str, bits: u16) {
        self.routes.insert(
            name.into(),
            Route {
                src: src.into(),
                dst: dst.into(),
                bits,
                from: vec![],
                to: vec![],
            },
        );
    }

    pub fn index(&self, name: &str) -> usize {
        if name == "Input" {
            0
        } else {
            self.names.iter().position(|s| s == name).unwrap()
        }
    }
}

impl Builder for Kernels {
    fn functions(&mut self) -> &mut String {
        &mut self.functions
    }
    fn main(&mut self) -> &mut String {
        &mut self.main
    }
    fn island(&mut self, name: &str) -> &mut Island {
        self.sites.entry(name.into()).or_default()
    }

    fn parameter(&mut self, edge: &str, value: u32) -> Result<(), String> {
        let route = self.routes.remove(edge).ok_or("missing parameter")?;
        let dst = route.dst;
        let local = self.island(&dst);
        local.scalar("parameter");
        local.function("load", &format!("parameter ^= {value}"));
        let _ = writeln!(
            self.functions,
            "\nfn supply_{edge}() {{ cant {dst}::load() }}"
        );
        Ok(())
    }

    fn route(&mut self, edge: &str, from: &[String], to: &[String]) -> Result<(), String> {
        let path = self.routes.get_mut(edge).ok_or("undeclared tensor")?;
        if from.is_empty() || from.len() != to.len() || !path.from.is_empty() {
            return Err("invalid tensor route".into());
        }
        path.from = from.to_vec();
        path.to = to.to_vec();
        Ok(())
    }
}

impl<'a> Network<'a> {
    /// Extract causal convolution, activation, residual and classifier stages.
    pub fn tcn(spec: &'a TcnStreamSpec, sample: &[i32]) -> Result<Self, String> {
        spec.validate().map_err(|e| e.to_string())?;
        let mut kernels = Kernels::from_mapping(spatial_map::Graph::classifiers(
            &[spec],
            Mapping::default(),
        )?)?;
        tcn::build(&mut kernels, spec)?;
        Self::measure(
            kernels,
            Reference::Tcn(spec),
            spec.window_len * spec.in_channels,
            1,
            sample,
        )
    }

    /// Extract normalize, QKV, attention and reversible feed-forward stages.
    pub fn transformer(net: &'a RevTransformer, sample: &[i32]) -> Result<Self, String> {
        net.validate().map_err(|e| e.to_string())?;
        let mut kernels =
            Kernels::from_mapping(spatial_map::Graph::transformer(net, Mapping::default())?)?;
        transformer::build(&mut kernels, net)?;
        let n = 2 * net.tokens * net.width;
        Self::measure(kernels, Reference::Transformer(net), n, n, sample)
    }

    /// Decode an ONNX QDQ graph, including QLinearMatMul and residual Add.
    pub fn qdq(bytes: &[u8], sample: &[i32]) -> Result<Self, String> {
        let model = crate::proto::model(bytes).map_err(|e| e.to_string())?;
        let net = crate::graph::lower(&model).map_err(|e| e.to_string())?;
        if net.stages.len() > super::MAX_STAGES {
            return Err("QDQ network exceeds stage limit".into());
        }
        let inputs = net.stages.first().ok_or("empty model")?.inputs();
        let outputs = net.stages.last().unwrap().outputs();
        let kernels = super::qdq::build(&net)?;
        Self::measure(kernels, Reference::Qdq(net), inputs, outputs, sample)
    }

    fn measure(
        kernels: Kernels,
        model: Reference<'a>,
        inputs: usize,
        outputs: usize,
        sample: &[i32],
    ) -> Result<Self, String> {
        let mut stages: Vec<_> = kernels
            .names
            .iter()
            .map(|name| Stage {
                name: name.clone(),
                ops: 1,
                state_words: 0,
            })
            .collect();
        for (name, site) in &kernels.sites {
            stages[kernels.index(name)].state_words +=
                site.scalar_words + kernels.rom.get(name).map_or(0, Vec::len);
        }
        let mut edges = Vec::new();
        for (name, path) in &kernels.routes {
            let (src, dst) = (kernels.index(&path.src), kernels.index(&path.dst));
            if src != dst {
                edges.push(Edge {
                    name: name.clone(),
                    src,
                    dst,
                    words: path.from.len(),
                    word_bits: path.bits,
                });
            }
        }
        let mut net = Self {
            kernels,
            model,
            inputs,
            outputs,
            graph: Graph { stages, edges },
        };
        let run = net.emit(1, Policy::default())?.verify(sample)?;
        for (stage, ops) in net.graph.stages.iter_mut().zip(run.stage_ops) {
            if ops == 0 {
                return Err(format!("inactive stage {}", stage.name));
            }
            stage.ops = ops;
        }
        Ok(net)
    }

    /// The calibrated, placement-independent DAG.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Place and lower exactly this network so stale plans cannot be emitted.
    pub fn emit(&self, k: usize, policy: Policy) -> Result<Program<'_>, String> {
        Program::lower(self, self.graph.partition(k, policy)?)
    }

    pub(super) fn reference(&self, x: &[i32]) -> Result<Vec<i32>, String> {
        Ok(match &self.model {
            Reference::Tcn(spec) => {
                let bytes = x.iter().map(|&v| v as i8).collect::<Vec<_>>();
                vec![
                    eval_tcn_reference(spec, &bytes)
                        .map_err(|e| e.to_string())?
                        .predicted_class as i32,
                ]
            }
            Reference::Transformer(net) => rev_transformer::forward(net, x),
            Reference::Qdq(net) => crate::requant::values(net, x).pop().unwrap(),
        })
    }
}

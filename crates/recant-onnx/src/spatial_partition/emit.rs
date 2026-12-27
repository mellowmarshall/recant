use super::{
    Network, Plan,
    graph::{Kernels, Reference},
    transport,
};
use crate::spatial_emit::circuit::{Island, schedule};
use crate::spatial_map::Arch;
use recant_mir::{
    interp::{self, State},
    ir::{Dir, Module},
    spatial::SpatialProgram,
    wf,
};
use std::fmt::Write;
use std::ops::Range;

/// Prefix declared kernel identifiers as whole tokens before co-location.
/// Local bindings and Recant keywords remain scoped to their procedures.
fn qualify(out: &mut String, site: &Island, name: &str, src: &str) {
    for chunk in src.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        let token = chunk.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        if site.symbols.contains(token) {
            out.push_str(name);
            out.push('_');
        }
        out.push_str(chunk);
    }
}

struct Placement<'a> {
    kernels: &'a Kernels,
    owners: Vec<usize>,
}

impl<'a> Placement<'a> {
    fn owner(&self, site: &str) -> usize {
        self.owners[self.kernels.index(site)]
    }

    fn render(&self, net: &Network<'_>, plan: &Plan) -> Result<String, String> {
        let mut islands: Vec<_> = plan.islands.iter().map(|_| Island::default()).collect();
        let mut calls = format!(
            "{}\nfn main() {{\n{}}}\n",
            self.kernels.functions, self.kernels.main
        );
        for (name, site) in &self.kernels.sites {
            let id = self.owner(name);
            let region = &mut islands[id];
            qualify(&mut region.state, site, name, &site.state);
            qualify(&mut region.functions, site, name, &site.functions);
            if let Some(rom) = self.kernels.rom.get(name) {
                let _ = writeln!(region.state, "    {name}_table: [u32; {}]", rom.len());
            }
            calls = calls.replace(&format!("{name}::"), &format!("Island{id}::{name}_"));
        }
        let mut routes = String::new();
        let mut declarations = String::new();
        for (name, path) in &self.kernels.routes {
            let src = self.owner(&path.src);
            let dst = self.owner(&path.dst);
            let from: Vec<_> = path
                .from
                .iter()
                .map(|s| format!("{}_{s}", path.src))
                .collect();
            let to: Vec<_> = path
                .to
                .iter()
                .map(|s| format!("{}_{s}", path.dst))
                .collect();
            if src == dst {
                let mut swaps = String::new();
                for (a, b) in from.iter().zip(&to) {
                    let _ = writeln!(swaps, "{a} <=> {b}");
                }
                islands[src].function(&format!("local_{name}"), &swaps);
                let _ = writeln!(
                    routes,
                    "\nfn route_{name}() {{ cant Island{src}::local_{name}() }}"
                );
            } else {
                let (_, link) = plan
                    .links
                    .iter()
                    .find(|(i, _)| net.graph.edges[*i].name == *name)
                    .ok_or("missing link")?;
                islands[src].port(name, &from, true);
                islands[dst].port(name, &to, false);
                schedule(
                    &mut routes,
                    name,
                    &format!("Island{src}"),
                    &format!("Island{dst}"),
                    from.len(),
                    link.capacity,
                    false,
                );
                let _ = writeln!(
                    declarations,
                    "channel {name}: Stream<u32, {}> from Island{src} to Island{dst} via {}",
                    link.capacity,
                    link.medium.name()
                );
            }
        }
        let mut source = String::from("edition \"2028\"\n");
        for (id, site) in islands.into_iter().enumerate() {
            site.render(&mut source, &format!("Island{id}"), Arch::S2Lal);
        }
        source.push_str(&declarations);
        source.push_str(&routes);
        source.push_str(&calls);
        Ok(source)
    }
}

/// Checked spatial topology, executable arithmetic and their common placement.
pub struct Program<'a> {
    pub(super) net: &'a Network<'a>,
    plan: Plan,
    source: String,
    spatial: SpatialProgram,
    module: Module,
    memory: Vec<u32>,
    input: Range<usize>,
    output: Range<usize>,
    owners: Vec<Option<usize>>,
    senders: Vec<Option<usize>>,
}

/// Evidence from a successful forward and inverse run on the same store.
#[derive(Debug, Eq, PartialEq)]
pub struct Verification {
    /// Output as signed words.
    pub output: Vec<i32>,
    /// Kernel work by stage index on this particular input.
    pub stage_ops: Vec<u64>,
    /// Word traversals per cut edge, including returns during uncomputation.
    pub transfers: Vec<usize>,
    /// Forward interpreter steps including routing.
    pub forward_steps: u64,
    /// Inverse interpreter steps including routing.
    pub backward_steps: u64,
}

impl<'a> Program<'a> {
    pub(super) fn lower(net: &'a Network<'a>, plan: Plan) -> Result<Self, String> {
        let fifo_words = plan
            .links
            .iter()
            .try_fold(0usize, |acc, (_, link)| acc.checked_add(link.capacity));
        if fifo_words.is_none_or(|n| n > crate::emit::MAX_ROM_WORDS) {
            return Err("excessive channel storage".into());
        }
        let mut owners = vec![0; net.graph.stages.len()];
        for (i, island) in plan.islands.iter().enumerate() {
            for &s in &island.stages {
                owners[s] = i;
            }
        }
        let placement = Placement {
            kernels: &net.kernels,
            owners,
        };
        let source = placement.render(net, &plan)?;
        let spatial = transport::lower(&source, &net.graph, &plan)?;
        let parsed = recant_syntax::contracts::parse(&source)
            .map_err(|e| format!("parse: {:?}", e.first()))?;
        let module = recant_mir::lower::lower(&parsed.program)
            .map_err(|e| format!("lower: {:?}", e.first()))?;
        let checked = wf::check(&module).map_err(|e| format!("R-MIR: {e:?}"))?;
        recant_mir::park::check(&checked).map_err(|e| format!("park: {e:?}"))?;
        let mut memory = vec![0; module.declared_memory(&parsed.arrays)];
        let prefix = |name: &str| format!("Island{}::{name}_", placement.owner(name));
        for (name, words) in &net.kernels.rom {
            let key = format!("{}table", prefix(name));
            let a = parsed
                .arrays
                .iter()
                .find(|a| a.name == key && a.len as usize == words.len())
                .ok_or_else(|| format!("missing {key}"))?;
            memory[a.base as usize..][..words.len()].copy_from_slice(words);
        }
        let tensor = |name: &str, n: usize| -> Result<Range<usize>, String> {
            let key = prefix(name);
            let start = module
                .vars
                .iter()
                .position(|v| v == &format!("{key}x0"))
                .ok_or("missing tensor")?;
            for i in 0..n {
                if module.vars.get(start + i) != Some(&format!("{key}x{i}")) {
                    return Err(format!("noncontiguous tensor {name}"));
                }
            }
            Ok(start..start + n)
        };
        let input = tensor("Input", net.inputs)?;
        let output = tensor(net.kernels.names.last().unwrap(), net.outputs)?;
        let names: Vec<_> = net
            .kernels
            .sites
            .keys()
            .map(|s| (prefix(s), net.kernels.index(s)))
            .collect();
        let owners = module
            .procs
            .iter()
            .map(|p| {
                names
                    .iter()
                    .find(|(s, _)| p.name.starts_with(s))
                    .map(|(_, i)| *i)
            })
            .collect();
        let mut senders = vec![None; module.procs.len()];
        for (i, ch) in spatial.topology.channels.iter().enumerate() {
            let sender = format!("Island{}::push_{}", ch.src.0, ch.name);
            let id = module
                .procs
                .iter()
                .position(|p| p.name == sender)
                .ok_or("missing sender")?;
            senders[id] = Some(i);
        }
        Ok(Self {
            net,
            plan,
            source,
            spatial,
            module,
            memory,
            input,
            output,
            owners,
            senders,
        })
    }

    /// Placement used to construct both lowerings.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    /// Complete Edition 2028 source.
    pub fn source(&self) -> &str {
        &self.source
    }
    /// Checked one-pass SPSC ownership and credit trace.
    pub fn spatial(&self) -> &SpatialProgram {
        &self.spatial
    }
    /// Full lowered inference, including every channel call and uncall.
    pub fn module(&self) -> &Module {
        &self.module
    }
    /// Initial data memory including any packed QDQ tables.
    pub fn memory(&self) -> &[u32] {
        &self.memory
    }

    /// Start and expected end stores in backend order.
    pub fn stores(&self, x: &[i32]) -> Result<(Vec<u32>, Vec<u32>), String> {
        if x.len() != self.input.len() || x.iter().any(|&v| i8::try_from(v).is_err()) {
            return Err("expected one signed byte tensor".into());
        }
        let mut start = vec![0; self.module.vars.len()];
        start.extend_from_slice(&self.memory);
        let mut end = start.clone();
        for (i, &v) in self.input.clone().zip(x) {
            start[i] = v as u32;
        }
        if !matches!(self.net.model, Reference::Transformer(_)) {
            end.clone_from(&start);
        }
        let reference = self.net.reference(x)?;
        if reference.len() != self.output.len() {
            return Err("wrong reference width".into());
        }
        for (i, v) in self.output.clone().zip(reference) {
            end[i] = v as u32;
        }
        Ok((start, end))
    }

    /// Compare the complete live store to the independent golden, then
    /// reverse the actual result including flags, FIFOs and table memory.
    pub fn verify(&self, x: &[i32]) -> Result<Verification, String> {
        let (start, want) = self.stores(x)?;
        let checked = wf::check(&self.module).map_err(|e| format!("{e:?}"))?;
        let initial = State::flat(self.module.vars.len(), &start).ok_or("bad initial state")?;
        let mut transfers = vec![0usize; self.plan.links.len()];
        let mut stage_ops = vec![0; self.net.graph.stages.len()];
        let (mut forward_steps, mut backward_steps) = (0, 0);
        const LIMIT: u32 = 50_000_000;
        let end = interp::run_bounded(&checked, Dir::Forward, LIMIT, initial.clone(), |s| {
            forward_steps += 1;
            if let interp::Ran::Instr(recant_mir::invert::Oriented::Call { proc, .. }) = s.ran
                && let Some(i) = self.senders[proc]
            {
                transfers[i] += 1;
            }
            if let Some(i) = s.proc.and_then(|p| self.owners[p]) {
                stage_ops[i] += 1;
            }
        })
        .map_err(|e| format!("forward: {e:?}"))?;
        if Some(&end) != State::flat(self.module.vars.len(), &want).as_ref() {
            return Err("forward store differs from golden inference".into());
        }
        for ((edge, _), &n) in self.plan.links.iter().zip(&transfers) {
            if n == 0 || !n.is_multiple_of(self.net.graph.edges[*edge].words) {
                return Err("incomplete tensor transfer".into());
            }
        }
        let output = end.vars[self.output.clone()]
            .iter()
            .map(|v| v.w as i32)
            .collect();
        let back =
            interp::run_bounded(&checked, Dir::Backward, LIMIT, end, |_| backward_steps += 1)
                .map_err(|e| format!("backward: {e:?}"))?;
        if back != initial {
            return Err("inverse failed to restore initial store".into());
        }
        Ok(Verification {
            output,
            stage_ops,
            transfers,
            forward_steps,
            backward_steps,
        })
    }
}

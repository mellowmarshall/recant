#![doc = "Dense MIR keys and disjoint input and output ports for one burst per edge."]

use super::{Arch, Mapping, SpatialAiPlan, Stage, Work};
use crate::rev_transformer::RevTransformer;
use crate::tcn::TcnStreamSpec;
use recant_mir::spatial::{
    ChannelId, ChannelOp, ChannelSpec, RegionId, RegionProgram, RegionSpec, SpatialProgram, wf,
};

impl Stage {
    /// Refuse unsupported placements before creating any traces.
    pub fn placement(self, mapping: Mapping) -> Result<Arch, String> {
        match self {
            Self::Convolution | Self::Qkv if mapping.linear == Arch::Rtwo => {
                Err("linear projections require optical, 2lal or s2lal".into())
            }
            Self::Convolution | Self::Qkv => Ok(mapping.linear),
            _ if mapping.electrical == Arch::OpticalMzi => {
                Err(format!("{self:?} requires an electrical region"))
            }
            _ => Ok(mapping.electrical),
        }
    }
}

pub(crate) struct Graph {
    mapping: Mapping,
    stages: Vec<Stage>,
    program: SpatialProgram,
    pub macs: u64,
}

impl Graph {
    fn new(mapping: Mapping) -> Self {
        Self {
            mapping,
            stages: Vec::new(),
            program: SpatialProgram::default(),
            macs: 0,
        }
    }

    fn region(&mut self, stage: Stage, name: impl Into<String>) -> Result<RegionId, String> {
        let arch = stage.placement(self.mapping)?;
        let id = RegionId(self.stages.len() as u32);
        self.stages.push(stage);
        self.program.topology.regions.push(RegionSpec {
            id,
            name: name.into(),
            arch: arch.target(),
            clock_period_ps: arch.period_ps(),
            local_words: 0,
        });
        self.program.regions.push(RegionProgram {
            region: id,
            allows_horizon: stage == Stage::Output,
            ops: Vec::new(),
        });
        Ok(id)
    }

    fn stream(
        &mut self,
        name: impl Into<String>,
        src: RegionId,
        dst: RegionId,
        word_bits: u16,
        words: usize,
    ) {
        let topology = &mut self.program.topology;
        let channel = ChannelId(topology.channels.len() as u32);
        topology.channels.push(ChannelSpec {
            id: channel,
            name: name.into(),
            word_bits,
            capacity: words,
            src,
            dst,
            link: self.mapping.link,
        });
        for endpoint in [src, dst] {
            let index = endpoint.0 as usize;
            let region = &mut topology.regions[index];
            let body = &mut self.program.regions[index];
            for _ in 0..words {
                let reg = region.local_words;
                let op = if endpoint == src {
                    region.local_words += 1;
                    ChannelOp::Send { channel, reg }
                } else if body.allows_horizon {
                    ChannelOp::Commit { channel }
                } else {
                    region.local_words += 1;
                    ChannelOp::Recv { channel, reg }
                };
                body.ops.push(op);
            }
        }
    }

    pub fn classifiers(models: &[&TcnStreamSpec], mapping: Mapping) -> Result<Self, String> {
        let mut g = Self::new(mapping);
        let input = g.region(Stage::Input, "Input")?;
        let bank = g.region(Stage::WeightController, "WeightController")?;
        let watcher = g.region(Stage::Watcher, "EnumWatcher")?;
        g.stream("head_schedule", bank, watcher, 32, 1);
        for (m, model) in models.iter().enumerate() {
            let mut prev = input;
            let len = model.window_len;
            for (i, layer) in model.layers.iter().enumerate() {
                let key = format!("{m}_{i}");
                let conv = g.region(Stage::Convolution, format!("Conv{key}"))?;
                let act = g.region(Stage::ResidualRelu, format!("ResidualRelu{key}"))?;
                g.stream(format!("schedule{key}"), bank, conv, 32, 1);
                g.stream(
                    format!("window{key}"),
                    prev,
                    conv,
                    8,
                    len * layer.in_channels,
                );
                g.stream(format!("acc{key}"), conv, act, 32, len * layer.out_channels);
                if layer.residual {
                    g.stream(format!("skip{key}"), prev, act, 8, len * layer.in_channels);
                }
                for oc in 0..layer.out_channels {
                    for t in 0..len {
                        layer.for_each_causal_tap(len, oc, t, |_, _| g.macs += 1);
                    }
                }
                prev = act;
            }
            g.stream(
                format!("features{m}"),
                prev,
                watcher,
                8,
                len * model.head.in_channels,
            );
        }
        let output = g.region(Stage::Output, "Output")?;
        g.stream("class_id", watcher, output, 8, 1);
        Ok(g)
    }

    pub fn transformer(net: &RevTransformer, mapping: Mapping) -> Result<Self, String> {
        let mut g = Self::new(mapping);
        let bank = g.region(Stage::WeightController, "WeightController")?;
        let mut prev = g.region(Stage::Input, "Input")?;
        let n = net.tokens * net.width;
        for (i, block) in net.blocks.iter().enumerate() {
            let norm = g.region(Stage::Normalize, format!("Normalize{i}"))?;
            let qkv = g.region(Stage::Qkv, format!("Qkv{i}"))?;
            let att = g.region(Stage::Attention, format!("Attention{i}"))?;
            let ffn = g.region(Stage::ReversibleFfn, format!("ReversibleFfn{i}"))?;
            g.stream(format!("streams{i}"), prev, norm, 8, 2 * n);
            g.stream(format!("qkv_schedule{i}"), bank, qkv, 32, 1);
            g.stream(format!("normalized{i}"), norm, qkv, 8, n);
            g.stream(format!("qkv{i}"), qkv, att, 32, 3 * n);
            g.stream(format!("head_schedule{i}"), bank, att, 32, 1);
            g.stream(format!("attention{i}"), att, ffn, 8, n);
            g.stream(format!("residual{i}"), norm, ffn, 8, 2 * n);
            g.stream(format!("ffn_schedule{i}"), bank, ffn, 32, 1);
            for p in &block.attention.qkv {
                let taps = p.w.iter().filter(|&&v| v != p.zw).count();
                g.macs += (taps * net.tokens) as u64;
            }
            prev = ffn;
        }
        let output = g.region(Stage::Output, "Output")?;
        g.stream("tokens", prev, output, 8, 2 * n);
        Ok(g)
    }

    pub(crate) fn partition(self) -> Result<(Vec<Stage>, SpatialProgram), String> {
        check(&self.program, &self.stages)?;
        Ok((self.stages, self.program))
    }

    pub(super) fn finish(self, name: String, work: Work) -> Result<SpatialAiPlan, String> {
        let mapping = self.mapping;
        let (stages, program) = self.partition()?;
        Ok(SpatialAiPlan {
            name,
            work,
            mapping,
            stages,
            program,
        })
    }
}

/// MIR checks capacity, ownership, balance, clock, width and deadlock.
/// Inference also requires a single, nonempty, terminal burst.
fn check(p: &SpatialProgram, stages: &[Stage]) -> Result<(), String> {
    wf::check(p).map_err(|e| e.to_string())?;
    let output = p.topology.channels.last().ok_or("missing output channel")?;
    if stages.last() != Some(&Stage::Output) || output.dst.0 as usize != stages.len() - 1 {
        return Err("missing output region".into());
    }
    if p.topology
        .channels
        .iter()
        .enumerate()
        .any(|(i, ch)| ch.id.0 as usize != i)
    {
        return Err("expected dense channel IDs".into());
    }
    let mut launches = vec![0; p.topology.channels.len()];
    if stages.len() != p.regions.len()
        || stages.iter().filter(|&&s| s == Stage::Output).count() != 1
    {
        return Err("expected one role per region and a single output".into());
    }
    for (body, stage) in p.regions.iter().zip(stages) {
        if body.ops.is_empty() || body.allows_horizon != (*stage == Stage::Output) {
            return Err("empty region or misplaced horizon".into());
        }
        for op in &body.ops {
            match op {
                ChannelOp::Commit { channel } if *channel == output.id => {}
                ChannelOp::Send { channel, .. } if !body.allows_horizon => {
                    launches[channel.0 as usize] += 1
                }
                ChannelOp::Recv { channel, .. }
                    if *channel != output.id && !body.allows_horizon => {}
                _ => return Err("unexpected operation at inference boundary".into()),
            }
        }
    }
    if p.topology
        .channels
        .iter()
        .zip(launches)
        .any(|(ch, count)| ch.capacity != count)
    {
        return Err("expected a full burst per channel".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

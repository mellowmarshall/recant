#![doc = "One inference per checked ONNX burst graph. The mapper separates port movement from arithmetic. Bind its independent send registers to reference tensor values before timing the unmodified graph."]

#[path = "../../../recant-onnx/fixtures/baby_jev.rs"]
mod baby_jev;
#[path = "../../../recant-onnx/fixtures/transformer.rs"]
mod transformer;

use super::cases::BridgeCase;
use super::{SpatialBridgeError, execute_and_verify_mir_parity};
use recant_mir::spatial::{ChannelOp, LinkKind, SpatialState};
use recant_onnx::spatial_map::{Mapping, SpatialAiPlan};
use recant_onnx::tcn::{TcnStreamSpec, eval_tcn_reference};
use recant_onnx::tcn_parked::ParkedWeightConfig::SharedValues;
use recant_onnx::transformer_parked::TransformerParkPolicy::SharedBank;
use recant_onnx::{attention, linear, norm, rev_transformer};
use std::collections::BTreeMap;

/// [I] UNCALIBRATED arithmetic and storage work measured separately by the mapper.
#[derive(Clone, Debug, PartialEq)]
pub struct Inference {
    /// Parked-model compute time under the mapper's serial issue assumption.
    pub compute_ps: u64,
    /// Arithmetic and control energy.
    pub compute_pj: f64,
    /// Parked weight energy.
    pub retention_pj: f64,
    /// Completed inference traces per second of simulated GALS wall time.
    pub traces_per_s: f64,
    /// Inferences per second assuming serial compute followed by timed transport.
    pub inferences_per_s: f64,
    /// Timed fabric, compute and retention energy per inference.
    pub total_pj: f64,
}

type Bursts = BTreeMap<String, Vec<u32>>;

fn bytes(values: &[i32]) -> Vec<u32> {
    values.iter().map(|&v| u32::from(v as u8)).collect()
}

fn tcn_bursts(spec: &TcnStreamSpec) -> Result<Bursts, SpatialBridgeError> {
    let n = spec.window_len;
    let window = vec![spec.layers[0].requant.input_zero() as i8; spec.in_channels * n];
    let result =
        eval_tcn_reference(spec, &window).map_err(|e| SpatialBridgeError::Plan(e.to_string()))?;
    let mut bursts = Bursts::new();
    let mut input: Vec<i32> = window.into_iter().map(i32::from).collect();
    for (i, layer) in spec.layers.iter().enumerate() {
        bursts.insert(format!("window0_{i}"), bytes(&input));
        if layer.residual {
            bursts.insert(format!("skip0_{i}"), bytes(&input));
        }
        let mut accumulators = vec![];
        for oc in 0..layer.out_channels {
            for t in 0..n {
                let mut sum = layer.biases[oc];
                for ic in 0..layer.in_channels {
                    for k in 0..layer.kernel_size {
                        let delay = (layer.kernel_size - 1 - k) * layer.dilation;
                        if let Some(time) = t.checked_sub(delay) {
                            let x = input[ic * n + time] - layer.requant.input_zero();
                            let w = layer.weights
                                [(oc * layer.in_channels + ic) * layer.kernel_size + k];
                            sum += x * (i32::from(w) - layer.requant.weight_zero());
                        }
                    }
                }
                accumulators.push(sum as u32);
            }
        }
        bursts.insert(format!("acc0_{i}"), accumulators);
        input.clone_from(&result.layer_outputs[i]);
    }
    bursts.insert("features0".into(), bytes(&input));
    bursts.insert("class_id".into(), vec![result.predicted_class as u32]);
    Ok(bursts)
}

fn transformer_bursts(net: &rev_transformer::RevTransformer) -> Bursts {
    let input = &transformer::INPUT;
    let block = &net.blocks[0];
    let second: Vec<_> = input
        .chunks_exact(2 * net.width)
        .flat_map(|row| row[net.width..].iter().copied())
        .collect();
    let normalized = norm::eval(&block.norm1, &second);
    let qkv = block
        .attention
        .qkv
        .iter()
        .flat_map(|layer| {
            let mut acc = layer.clone();
            acc.requant = linear::LinearRequant::Exact;
            linear::eval_layer(&acc, &normalized)
                .into_iter()
                .map(|v| v as u32)
        })
        .collect();
    Bursts::from([
        ("streams0".into(), bytes(input)),
        ("normalized0".into(), bytes(&normalized)),
        ("qkv0".into(), qkv),
        (
            "attention0".into(),
            bytes(&attention::eval_multi_head(&block.attention, &normalized)),
        ),
        ("residual0".into(), bytes(input)),
        (
            "tokens".into(),
            bytes(&rev_transformer::forward(net, input)),
        ),
    ])
}

/// Use the checked mapper's dense channel IDs. Control descriptors are
/// separate one-word bursts tagged with a deterministic bank request ID.
fn run(name: &str, plan: SpatialAiPlan, bursts: &Bursts) -> Result<BridgeCase, SpatialBridgeError> {
    let program = plan.program();
    let channels = &program.topology.channels;
    let mut offsets = vec![0; channels.len()];
    let mut initial = SpatialState::zeroed(&program.topology)?;
    for body in &program.regions {
        for &op in &body.ops {
            if let ChannelOp::Send { channel, reg } = op {
                let i = channel.0 as usize;
                let ch = &channels[i];
                let word = if ch.name.contains("schedule") {
                    channel.0 + 1
                } else {
                    *bursts
                        .get(&ch.name)
                        .and_then(|b| b.get(offsets[i]))
                        .ok_or(SpatialBridgeError::Mismatch("tensor burst shape"))?
                };
                initial.registers.get_mut(&body.region).unwrap()[reg] = word;
                offsets[i] += 1;
            }
        }
    }
    let run = execute_and_verify_mir_parity(program, &initial)?;
    let model = plan.roofline().map_err(SpatialBridgeError::Plan)?;
    let elapsed = run.forward.elapsed_ps;
    let inference = Inference {
        compute_ps: model.compute_ps,
        compute_pj: model.compute_pj,
        retention_pj: model.retention_pj,
        traces_per_s: 1e12 / elapsed as f64,
        inferences_per_s: 1e12 / (elapsed + u128::from(model.compute_ps)) as f64,
        total_pj: run.forward.total_pj + model.compute_pj + model.retention_pj,
    };
    Ok(BridgeCase {
        name: name.into(),
        program: program.clone(),
        run,
        inference: Some(inference),
    })
}

/// Generate and execute the canonical padded classifier and one-block,
/// two-head reversible transformer with identical placements on each fabric.
pub fn run_onnx_suite() -> Result<Vec<BridgeCase>, SpatialBridgeError> {
    let fixture = baby_jev::watcher();
    let spec = &fixture.classifiers[0].model;
    let net = transformer::stack(1, 2);
    let tcn = tcn_bursts(spec)?;
    let tokens = transformer_bursts(&net);
    let mut cases = Vec::new();
    for link in LinkKind::ALL {
        let mapping = Mapping {
            link,
            ..Mapping::default()
        };
        let classifier = SpatialAiPlan::for_tcn(spec, SharedValues, mapping)
            .map_err(SpatialBridgeError::Plan)?;
        cases.push(run("Baby Jev TCN", classifier, &tcn)?);
        let stack = SpatialAiPlan::for_transformer(&net, SharedBank, &transformer::INPUT, mapping)
            .map_err(SpatialBridgeError::Plan)?;
        cases.push(run("RevTransformer", stack, &tokens)?);
    }
    Ok(cases)
}

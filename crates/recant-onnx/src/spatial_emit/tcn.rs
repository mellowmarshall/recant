//! A causal NCL window through the classifier partition. The class is
//! copied before reversing the entire feature path, including all skips.

use super::circuit::{Builder, Island};
use super::kernels::{tap, winner};
use crate::requant::{QMAX, QMIN, thresholds_by};
use crate::tcn::{TcnHeadRequant, TcnLayer, TcnStreamSpec};
use std::fmt::Write;

fn convolution(island: &mut Island, layer: &TcnLayer, len: usize) -> (Vec<String>, Vec<String>) {
    let inputs = island.tensor("x", layer.in_channels * len);
    let sums = island.tensor("sum", layer.out_channels * len);
    let mut body = String::new();
    for (i, dst) in sums.iter().enumerate() {
        let oc = i / len;
        let _ = writeln!(body, "{dst} += {}", layer.biases[oc] as u32);
        layer.for_each_causal_tap(len, oc, i % len, |xi, wi| {
            let w = i32::from(layer.weights[wi]) - layer.requant.weight_zero();
            tap(&mut body, dst, &format!("({} - parameter)", inputs[xi]), w);
        });
    }
    island.function("convolve", &body);
    (inputs, sums)
}

fn activate(island: &mut Island, layer: &TcnLayer, table: &[i32], n: usize) -> Vec<String> {
    island.arithmetic();
    island.quantizer("requantize", table);
    let outputs = island.tensor("x", n);
    let mut body = String::new();
    for (i, dst) in outputs.iter().enumerate() {
        let _ = writeln!(body, "with {{ acc += sum{i}; cant requantize() }} do {{");
        if layer.residual {
            let zero = layer.requant.output_zero() as u32;
            let _ = writeln!(
                body,
                "    with {{ let total: u32 = q + skip{i} - {zero} }} do {{"
            );
            let _ = writeln!(
                body,
                "        if (total as i32) <$ -128 {{ {dst} -= 128 }} else {{"
            );
            let _ = writeln!(
                body,
                "            if (total as i32) >$ 127 {{ {dst} += 127 }} else {{ {dst} += total }}"
            );
            body.push_str("        }\n    }\n");
        } else {
            let _ = writeln!(body, "    {dst} += q");
        }
        body.push_str("}\n");
    }
    island.function("activate", &body);
    outputs
}

fn head(island: &mut Island, spec: &TcnStreamSpec, features: &[String]) -> Result<(), String> {
    let head = &spec.head;
    let n = spec.window_len;
    let pooled = island.tensor("pooled", head.in_channels);
    let logits = island.tensor("logit", head.num_classes);
    island.arithmetic();
    island.scalar("x0");
    let pool = thresholds_by(
        |v| spec.pool.eval_raw_sum(v, n),
        (QMIN * n as i32, QMAX * n as i32),
    );
    island.quantizer("pool", &pool);
    let mut body = String::new();
    for (p, row) in pooled.iter().zip(features.chunks_exact(n)) {
        body.push_str("with {\n");
        for v in row {
            let _ = writeln!(body, "    acc += {v}");
        }
        let _ = writeln!(body, "    cant pool()\n}} do {{ {p} += q }}");
    }
    let exact = matches!(head.requant, TcnHeadRequant::Exact { .. });
    if !exact {
        let range = head.acc_range().map_err(|e| e.to_string())?;
        island.quantizer(
            "requantize",
            &thresholds_by(|a| head.requant.apply(a), range),
        );
    }
    for (cls, dst) in logits.iter().enumerate() {
        let _ = writeln!(body, "with {{\n    acc += {}", head.biases[cls] as u32);
        for (i, v) in pooled.iter().enumerate() {
            let w = head.weights[cls * head.in_channels + i];
            tap(
                &mut body,
                "    acc",
                &format!("({v} - parameter)"),
                i32::from(w) - head.requant.weight_zero(),
            );
        }
        let result = if exact {
            "acc"
        } else {
            body.push_str("    cant requantize()\n");
            "q"
        };
        let _ = writeln!(body, "}} do {{ {dst} += {result} }}");
    }
    island.function("predict", &body);
    let mut copy = String::new();
    for i in 1..logits.len() {
        let _ = writeln!(copy, "if {} {{ x0 ^= {i} }}", winner(&logits, i));
    }
    island.function("classify", &copy);
    Ok(())
}

pub(crate) fn build(c: &mut impl Builder, spec: &TcnStreamSpec) -> Result<(), String> {
    let n = spec.window_len;
    let mut prev = String::from("Input");
    let mut x = c.island(&prev).tensor("x", n * spec.in_channels);
    let mut run = String::new();
    for (i, layer) in spec.layers.iter().enumerate() {
        let conv = format!("Conv0_{i}");
        let act = format!("ResidualRelu0_{i}");
        let schedule = format!("schedule0_{i}");
        c.parameter(&schedule, layer.requant.input_zero() as u32)?;
        if layer.residual {
            let skip = c.island(&prev).tensor("copy", x.len());
            let mut copy = String::new();
            for (dst, src) in skip.iter().zip(&x) {
                let _ = writeln!(copy, "{dst} ^= {src}");
            }
            c.island(&prev).function("fork", &copy);
            let side = c.island(&act).tensor("skip", x.len());
            c.route(&format!("skip0_{i}"), &skip, &side)?;
            let _ = writeln!(run, "    cant {prev}::fork()\n    cant route_skip0_{i}()");
        }
        let (inputs, sums) = convolution(c.island(&conv), layer, n);
        c.route(&format!("window0_{i}"), &x, &inputs)?;
        let acc = c.island(&act).tensor("sum", sums.len());
        c.route(&format!("acc0_{i}"), &sums, &acc)?;
        let range = layer.acc_range(n, i).map_err(|e| e.to_string())?;
        let table = thresholds_by(|a| layer.requant.apply(a, layer.relu), range);
        x = activate(c.island(&act), layer, &table, sums.len());
        let _ = writeln!(
            run,
            "    cant supply_{schedule}()\n    cant route_window0_{i}()\n    cant {conv}::convolve()\n    cant route_acc0_{i}()\n    cant {act}::activate()"
        );
        prev = act;
    }
    c.parameter("head_schedule", spec.head.requant.input_zero() as u32)?;
    let features = c.island("EnumWatcher").tensor("feature", x.len());
    c.route("features0", &x, &features)?;
    head(c.island("EnumWatcher"), spec, &features)?;
    let _ = writeln!(
        c.functions(),
        "\nfn compute_logits() {{\n{run}    cant route_features0()\n    cant supply_head_schedule()\n    cant EnumWatcher::predict()\n}}"
    );
    c.main().push_str("    cant compute_logits()\n    cant EnumWatcher::classify()\n    recant compute_logits()\n");
    Ok(())
}

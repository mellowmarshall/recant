//! Two-stream coupling. Move (a,b) to the update site, return (a',b)
//! while uncomputing F(b), then move it back for the local G(a') update.
//! Only the updated pair crosses the next block boundary.

use super::attention;
use super::circuit::{Builder, Island};
use super::kernels::{couple, tap};
use crate::emit_linear::{folded_layer, layer_table};
use crate::linear::LinearLayer;
use crate::norm::{Kind, Norm};
use crate::requant::{QMAX, QMIN, thresholds_by};
use crate::rev_transformer::RevTransformer;
use std::fmt::Write;

fn normalize(island: &mut Island, norm: &Norm, input: &[String]) -> Vec<String> {
    let d = norm.gain.len();
    let p = norm.precision();
    let output = island.tensor("normalized", input.len());
    for name in ["total", "squares", "variance", "root", "inverse"] {
        island.scalar(name);
    }
    let mut sqrt = String::new();
    for bit in (0..16).rev().map(|i| 1 << i) {
        let _ = writeln!(
            sqrt,
            "if (root + {bit}) * (root + {bit}) <= variance {{ root += {bit} }} fi (root & {bit}) != 0"
        );
    }
    sqrt.push_str("inverse += 16777216 / root");
    island.function("reciprocal", &sqrt);
    let mut affine = Vec::new();
    for j in 0..d {
        let first = (0..j)
            .find(|&k| norm.gain[k].abs() == norm.gain[j].abs() && norm.bias[k] == norm.bias[j]);
        let name = format!("affine{}", first.unwrap_or(j));
        if first.is_none() {
            island.quantizer(
                &name,
                &thresholds_by(|v| norm.affine(j, v), (-i32::MAX, i32::MAX - 1)),
            );
        }
        affine.push(name);
    }
    let mut body = String::new();
    for (idx, row) in input.chunks_exact(d).enumerate() {
        let mut stats = String::new();
        for x in row {
            if norm.kind == Kind::Layer {
                let _ = writeln!(stats, "total += {x}");
            }
            let _ = writeln!(stats, "squares += {x} * {x}");
        }
        let _ = writeln!(
            stats,
            "variance += (squares * {d} - total * total) * {} + {}",
            p * p,
            norm.floor()
        );
        island.function(&format!("stats{idx}"), &stats);
        let _ = writeln!(body, "cant stats{idx}()\ncant reciprocal()");
        for (j, x) in row.iter().enumerate() {
            let op = if norm.gain[j] < 0.0 { "-=" } else { "+=" };
            let _ = writeln!(
                body,
                "with {{ acc {op} ({x} * {d} - total) * {p} * inverse; cant {}() }} do {{ {} += q }}",
                affine[j],
                output[idx * d + j]
            );
        }
        let _ = writeln!(body, "recant reciprocal()\nrecant stats{idx}()");
    }
    island.function("normalize", &body);
    output
}

pub(super) fn quantize(island: &mut Island, name: &str, l: &LinearLayer) -> Result<(), String> {
    let table = layer_table(l, (QMIN, QMAX), 0).map_err(|e| e.to_string())?;
    island.quantizer(name, &table);
    Ok(())
}

/// The controller supplies the first folded coefficient of each bank
/// unconditionally (`qkv_schedule` / `ffn_schedule`), while multiplication by
/// `parameter` is gated on non-zero, non-unit (`±1`), non-power-of-two
/// (`±2^k`) weights. Zero, unit, and power-of-two taps use specialized local
/// add/subtract or shift updates, and all other coefficients are immediates
/// local to their projections.
fn matrix(body: &mut String, l: &LinearLayer, src: &[String], dst: &[String], bank: bool) {
    let (weights, bias) = folded_layer(l);
    for (token, row) in src.chunks_exact(l.k).enumerate() {
        for (j, &b) in bias.iter().enumerate() {
            let y = &dst[token * l.n + j];
            let _ = writeln!(body, "{y} += {}", b as u32);
            for (i, x) in row.iter().enumerate() {
                let weight = weights[j * l.k + i];
                if bank
                    && j == 0
                    && i == 0
                    && weight != 0
                    && !weight.unsigned_abs().is_power_of_two()
                {
                    let _ = writeln!(body, "{y} += {x} * parameter");
                } else {
                    tap(body, y, x, weight);
                }
            }
        }
    }
}

pub(super) fn projection(
    island: &mut Island,
    tag: &str,
    l: &LinearLayer,
    src: &[String],
    bank: bool,
) -> Result<Vec<String>, String> {
    let mut body = String::new();
    let sums = island.tensor(&format!("{tag}_sum"), l.n * l.tokens);
    let dst = island.tensor(tag, sums.len());
    matrix(&mut body, l, src, &sums, bank);
    let name = format!("quantize_{tag}");
    quantize(island, &name, l)?;
    for (sum, v) in sums.iter().zip(&dst) {
        let _ = writeln!(
            body,
            "with {{ acc += {sum}; cant {name}() }} do {{ {v} += q }}"
        );
    }
    island.function(&format!("project_{tag}"), &body);
    Ok(dst)
}

fn streams(x: &[String], d: usize) -> (Vec<String>, Vec<String>) {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for row in x.chunks_exact(2 * d) {
        a.extend_from_slice(&row[..d]);
        b.extend_from_slice(&row[d..]);
    }
    (a, b)
}

fn add_branch(island: &mut Island, name: &str, x: &[String], delta: &[String]) {
    let mut body = String::new();
    for (dst, increment) in x.iter().zip(delta) {
        couple(&mut body, dst, increment);
    }
    island.function(name, &body);
}

pub(crate) fn build(c: &mut impl Builder, net: &RevTransformer) -> Result<(), String> {
    let n = net.tokens * net.width;
    let mut prev = c.island("Input").tensor("x", 2 * n);
    for (i, block) in net.blocks.iter().enumerate() {
        let norm = format!("Normalize{i}");
        let qkv = format!("Qkv{i}");
        let att = format!("Attention{i}");
        let ffn = format!("ReversibleFfn{i}");
        let coefficient = |l: &LinearLayer| (l.w[0] - l.zw) as u32;
        let heads = &block.attention;
        c.parameter(&format!("qkv_schedule{i}"), coefficient(&heads.qkv[0]))?;
        c.parameter(&format!("head_schedule{i}"), heads.attn.scale.mul as u32)?;
        c.parameter(&format!("ffn_schedule{i}"), coefficient(&block.ffn[0]))?;

        let first = c.island(&norm);
        first.arithmetic();
        let pair = first.tensor("x", 2 * n);
        let (_, b) = streams(&pair, net.width);
        let normalized = normalize(first, &block.norm1, &b);
        c.route(&format!("streams{i}"), &prev, &pair)?;

        let opt = c.island(&qkv);
        let src = opt.tensor("x", n);
        let sums = opt.tensor("sum", 3 * n);
        let mut macs = String::new();
        for (j, layer) in heads.qkv.iter().enumerate() {
            matrix(&mut macs, layer, &src, &sums[j * n..], j == 0);
        }
        opt.function("project", &macs);
        c.route(&format!("normalized{i}"), &normalized, &src)?;
        let (raw, delta) = attention::build(c.island(&att), heads)?;
        c.route(&format!("qkv{i}"), &sums, &raw)?;

        let last = c.island(&ffn);
        last.arithmetic();
        prev = last.tensor("x", 2 * n);
        let (a, b) = streams(&prev, net.width);
        let f = last.tensor("delta", n);
        add_branch(last, "update_a", &a, &f);
        let normalized = normalize(last, &block.norm2, &a);
        let h = projection(last, "up", &block.ffn[0], &normalized, true)?;
        let g = projection(last, "down", &block.ffn[1], &h, false)?;
        add_branch(last, "update_b", &b, &g);
        c.route(&format!("attention{i}"), &delta, &f)?;
        c.route(&format!("residual{i}"), &pair, &prev)?;

        let _ = writeln!(
            c.functions(),
            "
fn branch_f{i}() {{
    cant {norm}::normalize()
    cant route_normalized{i}()
    cant supply_qkv_schedule{i}()
    cant {qkv}::project()
    cant route_qkv{i}()
    cant supply_head_schedule{i}()
    cant {att}::attend()
    cant route_attention{i}()
}}

fn branch_g{i}() {{
    cant supply_ffn_schedule{i}()
    cant {ffn}::normalize()
    cant {ffn}::project_up()
    cant {ffn}::project_down()
}}"
        );
        let _ = writeln!(
            c.main(),
            "    cant route_streams{i}()
    cant branch_f{i}()
    cant route_residual{i}()
    cant {ffn}::update_a()
    recant route_residual{i}()
    recant branch_f{i}()
    cant route_residual{i}()
    cant branch_g{i}()
    cant {ffn}::update_b()
    recant branch_g{i}()"
        );
    }
    Ok(())
}

use super::graph::Kernels;
use crate::graph::{Net, Stage};
use crate::spatial_emit::{
    circuit::{Builder, Island},
    kernels::{tap, winner},
};
use std::fmt::Write;

/// Eight nearby outputs fit as a minimum and eight three-bit offsets.
/// Otherwise pack four independent bytes. Check the whole table first.
fn lookup(site: &mut Island, rom: &mut Vec<u32>, name: &str, values: &[i32]) {
    debug_assert!(values.len().is_multiple_of(8));
    let base = rom.len();
    let small = values
        .as_chunks::<8>()
        .0
        .iter()
        .all(|row| row.iter().max().unwrap() - row.iter().min().unwrap() <= 7);
    let (width, body) = if small {
        (
            8,
            "(packed & 255) + ((packed >> (8 + (index & 7) * 3)) & 7)",
        )
    } else {
        (4, "((packed >> ((index & 3) * 8)) & 255)")
    };
    for row in values.chunks_exact(width) {
        let mut word = 0;
        if small {
            let min = *row.iter().min().unwrap();
            word = (min + 128) as u32;
            for (i, &v) in row.iter().enumerate() {
                word |= ((v - min) as u32) << (8 + i * 3);
            }
        } else {
            for (i, &v) in row.iter().enumerate() {
                word |= ((v + 128) as u32) << (i * 8);
            }
        }
        rom.push(word);
    }
    site.function(
        name,
        &format!("with {{ packed ^= table[{base} + index / {width}] }} do {{ q += {body} - 128 }}"),
    );
}

fn read(body: &mut String, out: &str, name: &str, index: &str) {
    let _ = writeln!(
        body,
        "with {{ index += {index}; cant {name}() }} do {{ {out} += q }}"
    );
}

fn kernel(site: &mut Island, stage: &Stage, i: usize, table: &[i32]) -> Result<Vec<u32>, String> {
    let a = site.tensor("a", stage.inputs());
    let y = site.tensor("x", stage.outputs());
    let mut body = String::new();
    let mut rom = vec![];
    match stage {
        Stage::Layer(layer) => {
            site.arithmetic();
            site.quantizer("quantize", table);
            let (weights, bias) = crate::requant::folded(layer);
            for (j, out) in y.iter().enumerate() {
                let _ = writeln!(body, "with {{\n    acc += {}", bias[j] as u32);
                layer.for_each_tap(j, |v, w| tap(&mut body, "    acc", &a[v], weights[w]));
                let _ = writeln!(body, "    cant quantize()\n}} do {{ {out} += q }}");
            }
        }
        Stage::Add(add) => {
            site.scalar("q");
            let b = site.tensor("b", add.n);
            lookup(site, &mut rom, "combine", table);
            for (j, out) in y.iter().enumerate() {
                read(
                    &mut body,
                    out,
                    "combine",
                    &format!("32896 + {} * 256 + {}", a[j], b[j]),
                );
            }
        }
        Stage::AvgPool(pool) => {
            site.arithmetic();
            let (keys, key) = pool.keys();
            let mut luts = vec![];
            let mut offset = 0;
            for (k, &pair) in keys.iter().enumerate() {
                let lut = pool.lut(pair, i).map_err(|e| e.to_string())?;
                luts.push(lut);
                let len = if lut {
                    256usize.pow(pair.0 as u32)
                } else {
                    crate::requant::STEPS
                };
                let block = &table[offset..offset + len];
                let name = format!("pool{k}");
                if lut {
                    lookup(site, &mut rom, &name, block);
                } else {
                    site.quantizer(&name, block);
                }
                offset += len;
            }
            for (j, out) in y.iter().enumerate() {
                let taps = pool.window.pool_taps(j);
                let name = format!("pool{}", key[j]);
                if luts[key[j]] {
                    let index = match taps.as_slice() {
                        [x] => format!("128 + {}", a[*x]),
                        [x, z] => format!("32896 + {} * 256 + {}", a[*x], a[*z]),
                        _ => return Err("invalid pooling table".into()),
                    };
                    read(&mut body, out, &name, &index);
                } else {
                    body.push_str("with {\n");
                    for x in taps {
                        let _ = writeln!(body, "    acc += {}", a[x]);
                    }
                    let _ = writeln!(body, "    cant {name}()\n}} do {{ {out} += q }}");
                }
            }
        }
        Stage::MaxPool(win) => {
            for (j, out) in y.iter().enumerate() {
                let values: Vec<_> = win.pool_taps(j).iter().map(|&v| a[v].clone()).collect();
                if let [only] = values.as_slice() {
                    let _ = writeln!(body, "{out} += {only}");
                } else {
                    for (n, v) in values.iter().enumerate() {
                        let _ = writeln!(body, "if {} {{ {out} += {v} }}", winner(&values, n));
                    }
                }
            }
        }
    }
    if !rom.is_empty() {
        site.scalar("index");
        site.scalar("packed");
        site.symbols.insert("table".into());
    }
    site.function("compute", &body);
    Ok(rom)
}

pub(super) fn build(net: &Net) -> Result<Kernels, String> {
    let tables = crate::emit::rom(net).map_err(|e| e.to_string())?.tables;
    let mut kernels = Kernels::default();
    kernels.island("Input").tensor("x", net.stages[0].inputs());
    let mut prepare = String::new();
    for (i, (stage, table)) in net.stages.iter().zip(tables).enumerate() {
        let op = match stage {
            Stage::Layer(l) if l.conv.is_some() => "Conv",
            Stage::Layer(_) => "Dense",
            Stage::Add(_) => "Add",
            Stage::AvgPool(_) => "Average",
            Stage::MaxPool(_) => "Max",
        };
        let dst = format!("{op}{i}");
        let rom = kernel(kernels.island(&dst), stage, i, &table)?;
        if !rom.is_empty() {
            kernels.rom.insert(dst.clone(), rom);
        }
        let inputs = match stage {
            Stage::Add(add) => vec![(add.inputs[0].0, "a"), (add.inputs[1].0, "b")],
            _ => vec![(i, "a")],
        };
        for (value, port) in inputs {
            let src = if value == 0 {
                "Input".to_string()
            } else {
                kernels.names[value - 1].clone()
            };
            let edge = format!("input{i}{port}");
            let site = kernels.island(&src);
            let send = site.tensor(&format!("copy{i}{port}"), stage.inputs());
            let mut copy = String::new();
            let mut recv = vec![];
            for (j, v) in send.iter().enumerate() {
                let _ = writeln!(copy, "{v} ^= x{j}");
                recv.push(format!("{port}{j}"));
            }
            site.function(&format!("fork_{edge}"), &copy);
            kernels.connect(&edge, &src, &dst, 8);
            kernels.route(&edge, &send, &recv)?;
            let _ = writeln!(
                prepare,
                "    cant {src}::fork_{edge}()\n    cant route_{edge}()"
            );
        }
        if i + 1 == net.stages.len() {
            kernels.functions = format!("\nfn prepare() {{\n{prepare}}}\n");
            kernels.main =
                format!("    cant prepare()\n    cant {dst}::compute()\n    recant prepare()\n");
        } else {
            let _ = writeln!(prepare, "    cant {dst}::compute()");
        }
        kernels.names.push(dst);
    }
    Ok(kernels)
}

use crate::bindgen_native::golden;
use crate::support::examples_dir;
use recant_ast::runs::{Outcome, runs};
use recant_syntax::host_layout::Layout;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Lane {
    path: String,
    high: Option<bool>,
    low: bool,
}

fn lanes(layout: &Layout, vars: &[recant_ast::ast::Name]) -> Vec<Option<Lane>> {
    let mut scalar = BTreeMap::new();
    for (key, path) in &layout.scalar_leaves {
        scalar.insert(
            key.clone(),
            Lane {
                path: path.clone(),
                high: None,
                low: false,
            },
        );
    }
    for wide in &layout.wide_scalars {
        scalar.insert(
            wide.words[0].clone(),
            Lane {
                path: wide.path.clone(),
                high: None,
                low: true,
            },
        );
        scalar.insert(
            wide.words[1].clone(),
            Lane {
                path: wide.path.clone(),
                high: Some(wide.signed),
                low: false,
            },
        );
    }
    let mut slot = 0;
    let mut out = vars
        .iter()
        .map(|var| {
            Some(scalar.get(&var.text).cloned().unwrap_or_else(|| {
                let path = format!("recant_slots[{slot}]");
                slot += 1;
                Lane {
                    path,
                    high: None,
                    low: false,
                }
            }))
        })
        .collect::<Vec<_>>();
    for (key, _, len) in &layout.arrays {
        let Some((_, path, count)) = layout.array_leaves.iter().find(|(k, _, _)| k == key) else {
            out.extend((0..*len).map(|_| None));
            continue;
        };
        let wide = layout.wide_arrays.iter().find(|(k, _)| k == key);
        for index in 0..*count {
            let path = if path.contains("[]") {
                path.replace("[]", &format!("[{index}]"))
            } else {
                let dims = layout
                    .array_dims
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| vec![*count]);
                let mut n = index;
                let mut indices = Vec::new();
                for dim in dims.iter().rev() {
                    indices.push(n % dim);
                    n /= dim;
                }
                format!(
                    "{path}{}",
                    indices
                        .iter()
                        .rev()
                        .map(|i| format!("[{i}]"))
                        .collect::<String>()
                )
            };
            out.push(Some(Lane {
                path: path.clone(),
                high: None,
                low: wide.is_some(),
            }));
            if let Some((_, signed)) = wide {
                out.push(Some(Lane {
                    path,
                    high: Some(*signed),
                    low: false,
                }));
            }
        }
    }
    out
}

fn scalar_type<'a>(path: &str, layout: &'a Layout) -> &'a str {
    let mut fields = &layout.globals;
    for part in path.split('.') {
        let key = part.split('[').next().unwrap();
        let Some(field) = fields.iter().find(|f| f.name == key) else {
            return "word";
        };
        match &field.kind {
            recant_syntax::host_layout::Kind::Word(t)
            | recant_syntax::host_layout::Kind::Array(_, t)
            | recant_syntax::host_layout::Kind::MultiArray(_, t) => return t,
            recant_syntax::host_layout::Kind::Record(t)
            | recant_syntax::host_layout::Kind::RecordArray(_, t) => {
                fields = &layout.records.iter().find(|r| r.name == *t).unwrap().fields;
            }
        }
    }
    unreachable!()
}

fn assign(paths: &[Option<Lane>], words: &[u32], layout: &Layout) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "s = KernelState()\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane else { continue };
        if lane.low {
            continue;
        }
        let value = if lane.high.is_some() {
            words[i - 1] as u64 | ((words[i] as u64) << 32)
        } else {
            words[i] as u64
        };
        let value = match scalar_type(&lane.path, layout) {
            "bool" => {
                if value != 0 {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            "i8" => (value as i8).to_string(),
            "u8" => (value as u8).to_string(),
            "i16" => (value as i16).to_string(),
            "u16" => (value as u16).to_string(),
            "i32" => (value as i32).to_string(),
            "i64" => (value as i64).to_string(),
            _ => value.to_string(),
        };
        body += &format!("s.{} = {value}\n", lane.path);
    }
    body
}

fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let value = if lane.high.is_some() {
            format!("(s.{} >> 32)", lane.path)
        } else {
            format!("int(s.{})", lane.path)
        };
        body += &format!(
            "assert ({value} & 0xFFFFFFFF) == {want}, ({:?}, {value}, {want})\n",
            lane.path
        );
    }
    body
}

#[test]
fn bindgen_python_committed_vectors_match_all_words_and_reverse() {
    for relative in [
        "../ed2027/const_fn_tables.rc",
        "../ed2027/const_records.rc",
        "../ed2027/strided_loops.rc",
        "../ed2027/tuples.rc",
        "../ed2027/record_arrays.rc",
        "../ed2027/retag_fsm.rc",
        "expressions.rc",
        "shift_rotate.rc",
        "call_swap.rc",
        "called_loop.rc",
        "dot_product.rc",
        "memory/burn.rc",
        "memory/park_wake.rc",
        "scoped/tagged_state.rc",
        "scoped/typed_packet.rc",
    ] {
        let file = examples_dir().join(relative);
        let src = std::fs::read_to_string(&file).unwrap();
        let parsed = recant_syntax::contracts::parse_file(&file, &src).unwrap();
        let layout = recant_syntax::host_layout::read_file_tagged(&file, &src, true).unwrap();
        let paths = lanes(&layout, &parsed.program.vars);
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            let expected = golden(
                file.to_str().unwrap(),
                &run.start,
                false,
                run.fuel,
                run.budget,
            );
            assert_eq!(expected, run.want, "{relative}");
            body += &assign(&paths, &run.start, &layout);
            body += "before = deepcopy(s)\n";
            match expected {
                Outcome::Ok(end) => {
                    body += "kernel_forward(s)\n";
                    body += &compare(&paths, &end);
                    let reverse = golden(file.to_str().unwrap(), &end, true, run.fuel, run.budget);
                    match reverse {
                        Outcome::Ok(start) => {
                            assert_eq!(start, run.start);
                            body += "kernel_backward(s)\n";
                            body += &compare(&paths, &start);
                        }
                        Outcome::Stop(stop) => {
                            body += &format!(
                                "before = deepcopy(s)\ntry:\n    kernel_backward(s)\n    assert False\nexcept RecantError as e:\n    assert e.stop == RecantStop.{stop}\nassert s == before\n"
                            );
                        }
                    }
                }
                Outcome::Stop(stop) => {
                    body += &format!(
                        "try:\n    kernel_forward(s)\n    assert False\nexcept RecantError as e:\n    assert e.stop == RecantStop.{stop}\nassert s == before\n"
                    );
                }
            }
        }
        super::python(&super::bindings(&file, "python", "kernel"), &body);
    }
}

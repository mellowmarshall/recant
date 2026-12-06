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
    let mut body = "{ const s = createKernelState();\n".to_string();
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
            "bool" => (value != 0).to_string(),
            "i8" => (value as i8).to_string(),
            "i16" => (value as i16).to_string(),
            "i32" => (value as i32).to_string(),
            "i64" => format!("{}n", value as i64),
            "u64" => format!("{value}n"),
            _ => value.to_string(),
        };
        body += &format!("s.{} = {value};\n", lane.path);
    }
    body + "let before = structuredClone(s);\n"
}

fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "assert.equal(Number(BigInt.asUintN(32, BigInt(s.{}) >> {shift}n)), {want});\n",
            lane.path
        );
    }
    body
}

pub(super) fn case(file: &std::path::Path, start: &[u32], fuel: u32, budget: u32) -> String {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    let paths = lanes(&layout, &parsed.program.vars);
    let mut body = assign(&paths, start, &layout);
    match golden(file.to_str().unwrap(), start, false, fuel, budget) {
        Outcome::Ok(end) => {
            body += "kernel_forward(s);\n";
            body += &compare(&paths, &end);
            match golden(file.to_str().unwrap(), &end, true, fuel, budget) {
                Outcome::Ok(restored) => {
                    assert_eq!(restored, start);
                    body += "kernel_backward(s); assert.deepEqual(s, before);\n";
                    body += &compare(&paths, start);
                }
                Outcome::Stop(stop) => {
                    body += &format!("stopped(kernel_backward, s, RecantStop.{stop});\n");
                }
            }
        }
        Outcome::Stop(stop) => {
            body += &format!("stopped(kernel_forward, s, RecantStop.{stop});\n");
            if let Outcome::Stop(stop) = golden(file.to_str().unwrap(), start, true, fuel, budget) {
                body += &format!("stopped(kernel_backward, s, RecantStop.{stop});\n");
            }
        }
    }
    body + "}\n"
}

pub(super) fn committed(suite: &mut super::Suite) {
    for relative in [
        "../ed2027/const_records.rc",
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
        "scoped/typed_packet.rc",
        "scoped/q16_import.rc",
    ] {
        let file = examples_dir().join(relative);
        let src = std::fs::read_to_string(&file).unwrap();
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            assert_eq!(
                golden(
                    file.to_str().unwrap(),
                    &run.start,
                    false,
                    run.fuel,
                    run.budget
                ),
                run.want
            );
            body += &case(&file, &run.start, run.fuel, run.budget);
        }
        suite.add(&file, &body);
    }
}

pub(super) fn arithmetic(suite: &mut super::Suite) {
    for (ty, ops) in [("u32", ["/", "%"]), ("i32", ["/$", "%$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out += 1; out += a {op} b; out += 2 }}"
            );
            let file = crate::support::Temp::with("js-division.rc", &src);
            let mut body = String::new();
            for (a, b) in [
                (0xfffffff9, 2),
                (7, 0xfffffffe),
                (0xfffffff9, 0xfffffffe),
                (0x80000000, 1),
                (0x80000000, 2),
                (0x80000000, 0xffffffff),
                (7, 0),
            ] {
                body += &case(file.path(), &[a, b, 9], 200000, 200000);
            }
            suite.add(file.path(), &body);
        }
    }
    for ty in ["i32", "i64"] {
        let unsigned = if ty == "i64" { "u64" } else { "u32" };
        let division = if ty == "i32" {
            "quotient += a /$ b; remainder += a %$ b;"
        } else {
            "quotient += a + b; remainder -= a - b;"
        };
        let src = format!(
            "edition \"2027\"\na: {ty}\nb: {ty}\ncount: {unsigned}\nquotient: {ty}\nremainder: {ty}\nleft: {ty}\nright: {unsigned}\nsigned_right: {ty}\nwrapping: {ty}\nrotated: {ty}\nrotated_back: {ty}\nfn main() {{ {division} left ^= a << count; right ^= (a as {unsigned}) >> count; signed_right ^= a >>$ count; wrapping += a * b + (0 - b); rotated rotl= count; rotated_back rotr= count }}"
        );
        let file = crate::support::Temp::with("js-arithmetic.rc", &src);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &src).unwrap();
        let min = if ty == "i64" {
            i64::MIN
        } else {
            i32::MIN as i64
        };
        let mut body = String::new();
        for (a, b, count) in [
            (-7, 2, 0),
            (-7, 2, 7),
            (-7, 2, 37),
            (7, -2, 1),
            (-7, -2, 31),
            (min, 1, 32),
            (min, 2, 33),
            (-1, 2, 63),
            (-1, 2, 64),
            (-1, 2, 65),
            (-1, 2, -1),
            (7, 0, 0),
            (min, -1, 0),
        ] {
            let values = [a, b, count, 0, 0, 0, 0, 0, 0, -1, -1];
            let mut start: Vec<u32> = values
                .into_iter()
                .flat_map(|v| {
                    if ty == "i64" {
                        vec![v as u32, ((v as u64) >> 32) as u32]
                    } else {
                        vec![v as u32]
                    }
                })
                .collect();
            start.resize(parsed.program.vars.len(), 0);
            body += &case(file.path(), &start, 200000, 200000);
        }
        suite.add(file.path(), &body);
    }
}

pub(super) fn wide(suite: &mut super::Suite) {
    let src = "edition \"2027\"\na: u64\nb: u64\ncount: u64\nsum: u64\ndifference: u64\nproduct: u64\nleft: u64\nright: u64\nfn main() { sum += a + b; difference -= a - b; product ^= a * b; left ^= a << count; right ^= a >> count }";
    let file = crate::support::Temp::with("js-wide-wrap.rc", src);
    let parsed = recant_syntax::contracts::parse_file(file.path(), src).unwrap();
    let mut body = String::new();
    for count in [0, 1, 31, 32, 63, 64, 65, 0x1_0000_0001] {
        let mut start: Vec<u32> = [u64::MAX, 2, count, 0, 0, 0, 0, 0]
            .into_iter()
            .flat_map(|v| [v as u32, (v >> 32) as u32])
            .collect();
        start.resize(parsed.program.vars.len(), 0);
        body += &case(file.path(), &start, 200000, 200000);
    }
    suite.add(file.path(), &body);
}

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

fn assign(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "{ var s State\n".to_string();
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
        body += &format!("set(&s.{}, {value})\n", go_path(&lane.path));
    }
    body + "before := s\n"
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
            "check(uint32(word(s.{}) >> {shift}) == {want})\n",
            go_path(&lane.path)
        );
    }
    body
}

pub(super) fn case(file: &std::path::Path, start: &[u32], fuel: u32, budget: u32) -> String {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    let paths = lanes(&layout, &parsed.program.vars);
    let expected = golden(file.to_str().unwrap(), start, false, fuel, budget);
    let mut body = assign(&paths, start);
    body += "check(testing.AllocsPerRun(5, func() { copy := before; Forward(&copy) }) == 0)\n";
    match expected {
        Outcome::Ok(end) => {
            body += "check(Forward(&s).Ok())\n";
            body += &compare(&paths, &end);
            body += "check(testing.AllocsPerRun(5, func() { copy := s; Backward(&copy) }) == 0)\n";
            match golden(file.to_str().unwrap(), &end, true, fuel, budget) {
                Outcome::Ok(restored) => {
                    assert_eq!(restored, start);
                    body += "check(Backward(&s).Ok()); check(s == before)\n";
                    body += &compare(&paths, start);
                }
                Outcome::Stop(stop) => {
                    body += &format!(
                        "before = s; check(Backward(&s) == Stop{stop}); check(s == before)\n"
                    );
                }
            }
        }
        Outcome::Stop(stop) => {
            body += &format!("check(Forward(&s) == Stop{stop}); check(s == before)\n");
            let reverse = golden(file.to_str().unwrap(), start, true, fuel, budget);
            if let Outcome::Stop(stop) = reverse {
                body += &format!("check(Backward(&s) == Stop{stop}); check(s == before)\n");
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
        suite.add(&super::bindings(&file, "recant"), &body);
    }
}

pub(super) fn arithmetic(suite: &mut super::Suite) {
    for (ty, ops) in [("u32", ["/", "%"]), ("i32", ["/$", "%$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out += 1; out += a {op} b; out += 2 }}"
            );
            let file = crate::support::Temp::with("go-division.rc", &src);
            let mut body = String::new();
            for (a, b) in [
                (0xfffffff9, 2),
                (7, 0xfffffffe),
                (0xfffffff9, 0xfffffffe),
                (0x80000000, 1),
                (0x80000000, 0xffffffff),
                (7, 0),
            ] {
                body += &case(file.path(), &[a, b, 9], 200000, 200000);
            }
            suite.add(&super::bindings(file.path(), "recant"), &body);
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
            "edition \"2027\"\na: {ty}\nb: {ty}\ncount: {unsigned}\nquotient: {ty}\nremainder: {ty}\nleft: {ty}\nright: {unsigned}\nsigned_right: {ty}\nwrapping: {ty}\nrotated: {ty}\nfn main() {{ {division} left ^= a << count; right ^= (a as {unsigned}) >> count; signed_right ^= a >>$ count; wrapping += a * b + (0 - b); rotated rotl= count }}"
        );
        let file = crate::support::Temp::with("go-arithmetic.rc", &src);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &src).unwrap();
        let min = if ty == "i64" {
            i64::MIN
        } else {
            i32::MIN as i64
        };
        let mut body = String::new();
        for (a, b, count) in [
            (-7, 2, 0),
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
            let values = [a, b, count, 0, 0, 0, 0, 0, 0, -1];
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
        suite.add(&super::bindings(file.path(), "recant"), &body);
    }
}

pub(super) fn wide(suite: &mut super::Suite) {
    let src = "edition \"2027\"\na: u64\nb: u64\ncount: u64\nsum: u64\ndifference: u64\nproduct: u64\nleft: u64\nright: u64\nfn main() { sum += a + b; difference -= a - b; product ^= a * b; left ^= a << count; right ^= a >> count }";
    let file = crate::support::Temp::with("go-wide-wrap.rc", src);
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
    suite.add(&super::bindings(file.path(), "recant"), &body);
}

fn go_path(raw: &str) -> String {
    raw.split('.')
        .map(|p| {
            if let Some(rest) = p.strip_prefix("recant_slots") {
                format!("RecantSlots{rest}")
            } else {
                let mut name = p.to_string();
                name[..1].make_ascii_uppercase();
                name
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

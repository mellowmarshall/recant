use crate::bindgen_native::golden;
use crate::support::{Temp, no_tools, recant, recant_tools};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use recant_syntax::host_layout::Kind;
use recant_syntax::host_layout::Layout;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(feature = "opt-in")]
pub(crate) const COMMITTED: [&str; 13] = [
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
];

pub(crate) struct Dir(PathBuf);

impl Dir {
    pub(crate) fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn bindgen_ok(file: &Path, lang: &str, name: &str, extra: &[&str]) -> String {
    let mut args = vec![
        "bindgen",
        file.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        name,
    ];
    args.extend(extra);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    r.out
}

pub(crate) fn bindgen_ok_no_tools(file: &Path, lang: &str, name: &str, extra: &[&str]) -> String {
    let mut args = vec![
        "bindgen",
        file.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        name,
    ];
    args.extend(extra);
    let r = recant_tools(&args, &no_tools());
    assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    r.out
}

#[derive(Clone)]
pub(crate) struct Lane {
    pub(crate) path: String,
    pub(crate) high: Option<bool>,
    pub(crate) low: bool,
}

pub(crate) fn lanes(layout: &Layout, vars: &[recant_ast::ast::Name]) -> Vec<Option<Lane>> {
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

pub(crate) fn file_layout(file: &Path) -> (Layout, Vec<Option<Lane>>) {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    let paths = lanes(&layout, &parsed.program.vars);
    (layout, paths)
}

#[cfg(feature = "opt-in")]
pub(crate) fn scalar_type<'a>(path: &str, layout: &'a Layout) -> &'a str {
    let mut fields = &layout.globals;
    for part in path.split('.') {
        let key = part.split('[').next().unwrap();
        let Some(field) = fields.iter().find(|f| f.name == key) else {
            return "word";
        };
        match &field.kind {
            Kind::Word(t) | Kind::Array(_, t) | Kind::MultiArray(_, t) => return t,
            Kind::Record(t) | Kind::RecordArray(_, t) => {
                fields = &layout.records.iter().find(|r| r.name == *t).unwrap().fields;
            }
        }
    }
    unreachable!()
}

pub(crate) fn word_index(paths: &[Option<Lane>], path: &str) -> usize {
    paths
        .iter()
        .position(|l| {
            l.as_ref()
                .is_some_and(|l| l.path == path && l.high.is_none())
        })
        .unwrap_or_else(|| panic!("no host lane {path}"))
}

pub(crate) struct Golden {
    pub(crate) start: Vec<u32>,
    pub(crate) forward: Outcome,
    pub(crate) backward_stop: Option<String>,
}

pub(crate) fn eval_golden(file: &Path, starts: &[(Vec<u32>, u32, u32)]) -> Vec<Golden> {
    let name = file.to_str().unwrap();
    starts
        .iter()
        .map(|(start, fuel, budget)| {
            let forward = golden(name, start, false, *fuel, *budget);
            let backward_stop = match &forward {
                Outcome::Ok(end) => {
                    assert_eq!(
                        golden(name, end, true, *fuel, *budget),
                        Outcome::Ok(start.clone())
                    );
                    None
                }
                Outcome::Stop(_) => match golden(name, start, true, *fuel, *budget) {
                    Outcome::Stop(s) => Some(s),
                    Outcome::Ok(_) => None,
                },
            };
            Golden {
                start: start.clone(),
                forward,
                backward_stop,
            }
        })
        .collect()
}

#[cfg(feature = "opt-in")]
pub(crate) fn mir_layout(file: &Path) -> (recant_mir::ir::Module, Layout, Vec<Option<Lane>>) {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    let paths = lanes(&layout, &parsed.program.vars);
    let (module, _) = recant_mir::lower::lower_contracted(&parsed).unwrap();
    (module, layout, paths)
}

#[cfg(feature = "opt-in")]
pub(crate) fn mir_module(file: &Path) -> (recant_mir::ir::Module, Vec<Option<Lane>>) {
    let (module, _, paths) = mir_layout(file);
    (module, paths)
}

#[cfg(feature = "opt-in")]
pub(crate) fn mir_run(
    checked: &recant_mir::wf::Checked<'_>,
    start: &[u32],
    backward: bool,
    fuel: u32,
    budget: u32,
) -> Outcome {
    let dir = if backward {
        recant_mir::ir::Dir::Backward
    } else {
        recant_mir::ir::Dir::Forward
    };
    match recant_mir::interp::run(checked, dir, fuel, budget, start) {
        Ok(ws) => Outcome::Ok(ws),
        Err(stop) => Outcome::Stop(stop.name().to_string()),
    }
}

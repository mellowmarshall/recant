use crate::{
    Result,
    circuit::Circuit,
    lut::{self, Table},
};
use std::{fs, path::Path, process::Command};

#[derive(Clone, Copy)]
pub struct Corner {
    pub name: &'static str,
    pub section: &'static str,
    pub temp: i32,
}

pub const TT: Corner = Corner {
    name: "TT",
    section: "typical",
    temp: 27,
};
pub const CORNERS: [Corner; 3] = [
    TT,
    Corner {
        name: "SS",
        section: "ss",
        temp: -40,
    },
    Corner {
        name: "FF",
        section: "ff",
        temp: 125,
    },
];

#[derive(Default)]
pub struct Bank {
    pub tables: [Vec<Table>; 3],
    models: Vec<String>,
}

pub fn resolution(intervals: usize, weak: bool) -> [usize; 3] {
    [
        intervals,
        if weak { intervals.max(64) } else { intervals },
        intervals,
    ]
}

impl Bank {
    pub fn bind(&mut self, root: &Path, c: &mut Circuit, intervals: usize) -> Result<()> {
        let grids = resolution(intervals, c.mos.iter().any(|m| m.weak));
        for model in &c.models {
            if self.models.contains(model) {
                continue;
            }
            if self.models.len() >= 64 {
                return Err("geometry budget exceeded".into());
            }
            for ((corner, tables), intervals) in CORNERS.iter().zip(&mut self.tables).zip(grids) {
                let hash = model.bytes().fold(0xcbf29ce484222325_u64, |a, b| {
                    (a ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
                let path = root.join(format!(
                    "discovery-{}-{intervals}-{hash:016x}.lut",
                    corner.name
                ));
                if !path.exists() {
                    let input = path.with_extension("models");
                    fs::write(&input, model).map_err(|e| e.to_string())?;
                    let result = Command::new("python3")
                        .arg(
                            Path::new(env!("CARGO_MANIFEST_DIR"))
                                .join("../../scripts/spice/resonant/extract.py"),
                        )
                        .arg(root)
                        .arg("gf180")
                        .arg(input)
                        .arg(&path)
                        .args([
                            "--extended",
                            "--corner",
                            corner.name,
                            "--intervals",
                            &intervals.to_string(),
                        ])
                        .output()
                        .map_err(|e| e.to_string())?;
                    if !result.status.success() {
                        return Err(String::from_utf8_lossy(&result.stderr).into());
                    }
                }
                tables.extend(lut::load(
                    &path,
                    std::slice::from_ref(model),
                    intervals,
                    true,
                    corner.name,
                )?);
            }
            self.models.push(model.clone());
        }
        for m in &mut c.mos {
            m.model = self
                .models
                .iter()
                .position(|model| *model == c.models[m.model])
                .unwrap();
        }
        c.models.clone_from(&self.models);
        Ok(())
    }
}

//! KLayout runs: the ORFS ASAP7 DRC deck and this crate's LVS deck
//! (`decks/asap7_2lal.lvs`), in batch mode.
//!
//! KLayout is installed by `scripts/layout/setup.sh` under the tools
//! directory ([`recant_spice::asap7::tools_dir`]), with a wrapper
//! `bin/klayout-batch` that sets its library paths; this module only calls
//! the wrapper. Each run works in its own directory, which the caller
//! owns.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use recant_spice::asap7::Flavor;

use crate::calibrate::{self, Case};
use crate::geometry::{self, Geometry};

/// The LVS deck.
pub const LVS_DECK: &str = include_str!("../decks/asap7_2lal.lvs");

/// DRC rules of the ORFS deck that a standalone cell cannot meet, each
/// with why: they hold for placed rows, not cells.
pub const PLACEMENT_RULES: &[(&str, &str)] = &[(
    "ACTIVE.LUP.1",
    "latch-up: every device within 30 um of a substrate or well tap; ASAP7 \
     cells have no taps (tap cells do), and the official \
     INVx1_ASAP7_75t_SRAM alone gets the same two items",
)];

/// The violations of `drc` outside [`PLACEMENT_RULES`].
pub fn cell_violations(drc: &BTreeMap<String, usize>) -> BTreeMap<String, usize> {
    drc.iter()
        .filter(|(k, _)| !PLACEMENT_RULES.iter().any(|(p, _)| p == k))
        .map(|(k, v)| (k.clone(), *v))
        .collect()
}

/// The KLayout installation.
#[derive(Debug, Clone)]
pub struct Tools {
    /// The batch wrapper.
    pub klayout: PathBuf,
    /// The ORFS ASAP7 DRC deck.
    pub drc_deck: PathBuf,
    /// The ORFS ASAP7 cell GDS directory.
    pub gds_dir: PathBuf,
    /// The ASAP7 library directory with the PEX netlists.
    pub lib_dir: PathBuf,
}

impl Tools {
    /// The tools under `dir`, or an error naming the setup script.
    pub fn locate(dir: &Path) -> Result<Tools, String> {
        let t = Tools {
            klayout: dir.join("bin/klayout-batch"),
            drc_deck: dir.join("src/orfs/flow/platforms/asap7/drc/asap7.lydrc"),
            gds_dir: dir.join("src/orfs/flow/platforms/asap7/gds"),
            lib_dir: dir.join("asap7-lib"),
        };
        for p in [&t.klayout, &t.drc_deck, &t.gds_dir, &t.lib_dir] {
            if !p.exists() {
                return Err(format!(
                    "{}: missing (run scripts/layout/setup.sh)",
                    p.display()
                ));
            }
        }
        Ok(t)
    }

    /// Run the batch wrapper on `script` with the `-rd` variables `vars`;
    /// its combined output.
    fn run(&self, script: &Path, vars: &[(&str, &Path)]) -> Result<String, String> {
        let mut cmd = Command::new(&self.klayout);
        cmd.arg("-b").arg("-r").arg(script);
        for (k, v) in vars {
            cmd.arg("-rd").arg(format!("{k}={}", v.display()));
        }
        let out = cmd
            .output()
            .map_err(|e| format!("{}: {e}", self.klayout.display()))?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        if !out.status.success() {
            return Err(format!("klayout exited with {}:\n{text}", out.status));
        }
        Ok(text)
    }

    /// DRC of `gds` with the ORFS deck: the violation count per rule
    /// (empty when clean). The report goes to `dir/drc.lyrdb`.
    pub fn drc(&self, gds: &Path, dir: &Path) -> Result<BTreeMap<String, usize>, String> {
        let report = dir.join("drc.lyrdb");
        self.run(&self.drc_deck, &[("in_gds", gds), ("report_file", &report)])?;
        let text =
            std::fs::read_to_string(&report).map_err(|e| format!("{}: {e}", report.display()))?;
        Ok(violations(&text))
    }

    /// LVS of `gds` against the subcircuit in `schematic`: whether the
    /// netlists match, the extracted netlist (`dir/extracted.sp`) and the
    /// net geometry.
    pub fn lvs(&self, gds: &Path, schematic: &Path, dir: &Path) -> Result<Lvs, String> {
        self.lvs_in(gds, None, schematic, dir)
    }

    /// The ORFS GDS of the official cells of `flavor`.
    pub fn official_gds(&self, flavor: Flavor) -> PathBuf {
        self.gds_dir
            .join(format!("asap7sc7p5t_28_{}_220121a.gds", flavor.suffix()))
    }

    /// The PEX netlist text of the official cells of `flavor`.
    pub fn official_pex(&self, flavor: Flavor) -> Result<String, String> {
        let p = self.lib_dir.join(format!("pex_{}.sp", flavor.suffix()));
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// [`Tools::lvs`] of the top cell `cell` of `gds` (`None`: its only
    /// top cell).
    pub fn lvs_in(
        &self,
        gds: &Path,
        cell: Option<&str>,
        schematic: &Path,
        dir: &Path,
    ) -> Result<Lvs, String> {
        let deck = dir.join("lvs.lvs");
        std::fs::write(&deck, LVS_DECK).map_err(|e| e.to_string())?;
        let netlist = dir.join("extracted.sp");
        let geo = dir.join("geometry.geo");
        let top = cell.map(PathBuf::from);
        let report = dir.join("lvs.lvsdb");
        let mut vars: Vec<(&str, &Path)> = vec![
            ("in_gds", gds),
            ("schematic", schematic),
            ("report", &report),
            ("netlist", &netlist),
            ("geometry", &geo),
        ];
        if let Some(t) = &top {
            vars.push(("cell", t));
        }
        let log = self.run(&deck, &vars)?;
        let matched = match log.lines().rev().find(|l| l.starts_with("LVS-")) {
            Some("LVS-MATCH") => true,
            Some("LVS-MISMATCH") => false,
            _ => return Err(format!("no LVS verdict in the log:\n{log}")),
        };
        let extracted =
            std::fs::read_to_string(&netlist).map_err(|e| format!("{}: {e}", netlist.display()))?;
        Ok(Lvs {
            matched,
            extracted,
            geometry: read_geometry(&geo)?,
            log,
        })
    }

    /// The net geometry of the official cell `<base>_ASAP7_75t_<suffix>`
    /// from the ORFS GDS, matched to its PEX (a calibration case).
    pub fn official(&self, base: &str, flavor: Flavor, dir: &Path) -> Result<Case, String> {
        let sfx = flavor.suffix();
        let cell = format!("{base}_ASAP7_75t_{sfx}");
        let gds = self
            .gds_dir
            .join(format!("asap7sc7p5t_28_{sfx}_220121a.gds"));
        let deck = dir.join("lvs.lvs");
        std::fs::write(&deck, LVS_DECK).map_err(|e| e.to_string())?;
        let geo = dir.join(format!("{cell}.geo"));
        let cellp = PathBuf::from(&cell);
        self.run(
            &deck,
            &[
                ("in_gds", &gds),
                ("cell", &cellp),
                ("report", &dir.join(format!("{cell}.lvsdb"))),
                ("netlist", &dir.join(format!("{cell}.sp"))),
                ("geometry", &geo),
            ],
        )?;
        let text = self.official_pex(flavor)?;
        calibrate::case(&cell, &read_geometry(&geo)?, calibrate::pex(&text, &cell)?)
    }
}

fn read_geometry(p: &Path) -> Result<Geometry, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    geometry::parse(&text)
}

/// An LVS outcome.
#[derive(Debug, Clone)]
pub struct Lvs {
    /// Whether the layout matches the schematic.
    pub matched: bool,
    /// The extracted netlist (SPICE).
    pub extracted: String,
    /// The net geometry for the extraction.
    pub geometry: Geometry,
    /// KLayout's output.
    pub log: String,
}

/// The item count per category of a KLayout report database (`.lyrdb`).
pub fn violations(lyrdb: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let Some(items) = lyrdb.split("<items>").nth(1) else {
        return out;
    };
    for item in items.split("<item>").skip(1) {
        let cat = item
            .split("<category>")
            .nth(1)
            .and_then(|c| c.split("</category>").next())
            .unwrap_or("?")
            .trim_matches('\'')
            .to_string();
        *out.entry(cat).or_insert(0) += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{Layer, Rules};

    /// The LVS deck writes its layer numbers itself (KLayout reads them
    /// before any variable); they must be the rule file's.
    #[test]
    fn deck_layers_are_the_rule_files() {
        let l = Rules::asap7().layers;
        let want = |name: &str| -> Option<Layer> {
            Some(match name {
                "nwell" => l.nwell,
                "gate" => l.gate,
                "gcut" => l.gcut,
                "active" => l.active,
                "nselect" => l.nselect,
                "pselect" => l.pselect,
                "lig" => l.lig,
                "lisd" => l.lisd,
                "v0" => l.v0,
                "m1" => l.m1,
                "m2" => l.m2,
                "v1" => l.v1,
                "v2" => l.v2,
                "m3" => l.m3,
                "slvt" => l.slvt,
                "lvt" => l.lvt,
                "sram" => l.sram,
                "m1_lbl" => l.m1_pin,
                "m2_lbl" => l.m2_pin,
                _ => return None,
            })
        };
        let mut seen = 0;
        for line in LVS_DECK.lines() {
            let Some((name, rhs)) = line.split_once('=') else {
                continue;
            };
            let rhs = rhs.trim();
            let Some(args) = rhs
                .strip_prefix("input(")
                .or_else(|| rhs.strip_prefix("labels("))
                .and_then(|a| a.strip_suffix(')'))
            else {
                continue;
            };
            let (a, b) = args.split_once(',').expect("layer, datatype");
            let got = Layer(
                a.trim().parse().expect("layer"),
                b.trim().parse().expect("dt"),
            );
            let name = name.trim();
            assert_eq!(Some(got), want(name), "deck layer {name}");
            seen += 1;
        }
        assert_eq!(seen, 19);
    }

    #[test]
    fn counts_report_items() {
        let db = "<report-database><categories><category><name>M1.S.1</name></category>\
                  </categories><items><item><category>'M1.S.1'</category><cell>c</cell></item>\
                  <item><category>'M1.S.1'</category></item><item><category>V0.S.3</category>\
                  </item></items></report-database>";
        let v = violations(db);
        assert_eq!(v.get("M1.S.1"), Some(&2));
        assert_eq!(v.get("V0.S.3"), Some(&1));
        assert!(violations("<report-database><items>\n</items></report-database>").is_empty());
    }
}

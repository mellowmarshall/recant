//! KLayout runs: the ORFS ASAP7 DRC deck and this crate's LVS deck
//! (`decks/asap7_2lal.lvs`), in batch mode.
//!
//! KLayout is installed by `scripts/layout/setup.sh` under the tools
//! directory ([`recant_spice::asap7::tools_dir`]), with a wrapper
//! `bin/klayout-batch` that sets its library paths; this module only calls
//! the wrapper. Each run works in its own directory, which the caller
//! owns.
//!
//! The LVS deck names no layer number: the runner passes the rule file's
//! layers ([`Tools::layers`]) as one `-rd layers=key:layer/datatype,...`
//! variable ([`layer_table`]), keyed by the rule file's `layer.*` keys.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use recant_spice::asap7::Flavor;

use crate::calibrate::{self, Case};
use crate::geometry::{self, Geometry};
use crate::rules::{Layers, Rules};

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
    /// The layers the LVS deck reads (from `rules/asap7.rules`).
    pub layers: Layers,
}

/// The value of the LVS deck's `layers` variable: `key:layer/datatype`
/// for each layer of `l`, comma-separated.
pub fn layer_table(l: &Layers) -> String {
    l.named()
        .iter()
        .map(|(k, y)| format!("{k}:{}/{}", y.0, y.1))
        .collect::<Vec<_>>()
        .join(",")
}

/// The value of the LVS deck's `must_connect` variable: `rail:count`,
/// comma-separated.
pub fn must_table(must: &[(String, usize)]) -> String {
    must.iter()
        .map(|(n, k)| format!("{n}:{k}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The KLayout arguments to run `script` in batch mode with the `-rd`
/// variables `vars` and, given `layers`, the layer table.
fn args(script: &Path, vars: &[(&str, &Path)], layers: Option<&Layers>) -> Vec<String> {
    let mut a = vec!["-b".into(), "-r".into(), script.display().to_string()];
    for (k, v) in vars {
        a.push("-rd".into());
        a.push(format!("{k}={}", v.display()));
    }
    if let Some(l) = layers {
        a.push("-rd".into());
        a.push(format!("layers={}", layer_table(l)));
    }
    a
}

impl Tools {
    /// The tools under `dir`, or an error naming the setup script.
    pub fn locate(dir: &Path) -> Result<Tools, String> {
        let t = Tools {
            klayout: dir.join("bin/klayout-batch"),
            drc_deck: dir.join("src/orfs/flow/platforms/asap7/drc/asap7.lydrc"),
            gds_dir: dir.join("src/orfs/flow/platforms/asap7/gds"),
            lib_dir: dir.join("asap7-lib"),
            layers: Rules::asap7().layers,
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

    /// Run the batch wrapper on `script` with the `-rd` variables `vars`
    /// (and, given `layers`, the layer table); its combined output.
    fn run(
        &self,
        script: &Path,
        vars: &[(&str, &Path)],
        layers: Option<&Layers>,
    ) -> Result<String, String> {
        let out = Command::new(&self.klayout)
            .args(args(script, vars, layers))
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
        self.run(
            &self.drc_deck,
            &[("in_gds", gds), ("report_file", &report)],
            None,
        )?;
        let text =
            std::fs::read_to_string(&report).map_err(|e| format!("{}: {e}", report.display()))?;
        Ok(violations(&text))
    }

    /// LVS of `gds` against the subcircuit in `schematic`: whether the
    /// netlists match, the extracted netlist (`dir/extracted.sp`) and the
    /// net geometry. `must_connect` gives each rail that must appear on
    /// more than one net and how many ([`crate::Generated::must_connect`]):
    /// the deck takes exactly that count, and one net for any other rail.
    pub fn lvs(
        &self,
        gds: &Path,
        schematic: &Path,
        must_connect: &[(String, usize)],
        dir: &Path,
    ) -> Result<Lvs, String> {
        self.lvs_in(gds, None, schematic, must_connect, dir)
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

    #[doc = "LVS topology and name check without geometry extraction."]
    pub fn lvs_match(
        &self,
        gds: &Path,
        schematic: &Path,
        must_connect: &[(String, usize)],
        dir: &Path,
    ) -> Result<bool, String> {
        let (matched, _, _) = self.run_lvs(gds, None, schematic, must_connect, dir, None)?;
        Ok(matched)
    }

    /// [`Tools::lvs`] of the top cell `cell` of `gds` (`None`: its only
    /// top cell).
    pub fn lvs_in(
        &self,
        gds: &Path,
        cell: Option<&str>,
        schematic: &Path,
        must_connect: &[(String, usize)],
        dir: &Path,
    ) -> Result<Lvs, String> {
        let geo = dir.join("geometry.geo");
        let (matched, netlist, log) =
            self.run_lvs(gds, cell, schematic, must_connect, dir, Some(&geo))?;
        let extracted =
            std::fs::read_to_string(&netlist).map_err(|e| format!("{}: {e}", netlist.display()))?;
        Ok(Lvs {
            matched,
            extracted,
            geometry: read_geometry(&geo)?,
            log,
        })
    }

    fn run_lvs(
        &self,
        gds: &Path,
        cell: Option<&str>,
        schematic: &Path,
        must_connect: &[(String, usize)],
        dir: &Path,
        geo: Option<&Path>,
    ) -> Result<(bool, PathBuf, String), String> {
        let deck = dir.join("lvs.lvs");
        std::fs::write(&deck, LVS_DECK).map_err(|e| e.to_string())?;
        let netlist = dir.join("extracted.sp");
        let top = cell.map(PathBuf::from);
        let report = dir.join("lvs.lvsdb");
        let mut vars: Vec<(&str, &Path)> = vec![
            ("in_gds", gds),
            ("schematic", schematic),
            ("report", &report),
            ("netlist", &netlist),
        ];
        if let Some(geo) = geo {
            vars.push(("geometry", geo));
        }
        if let Some(t) = &top {
            vars.push(("cell", t));
        }
        let must = PathBuf::from(must_table(must_connect));
        if !must_connect.is_empty() {
            vars.push(("must_connect", &must));
        }
        let log = self.run(&deck, &vars, Some(&self.layers))?;
        let matched = match log.lines().rev().find(|l| l.starts_with("LVS-")) {
            Some("LVS-MATCH") => true,
            Some("LVS-MISMATCH") => false,
            _ => return Err(format!("no LVS verdict in the log:\n{log}")),
        };
        Ok((matched, netlist, log))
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
            Some(&self.layers),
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
    use crate::rules::Layer;

    /// The runner's `layers` variable is the rule file's layer table.
    #[test]
    fn lvs_args_carry_the_rule_files_layers() {
        let l = Rules::asap7().layers;
        let a = args(
            Path::new("d.lvs"),
            &[("in_gds", Path::new("c.gds"))],
            Some(&l),
        );
        assert_eq!(&a[..5], ["-b", "-r", "d.lvs", "-rd", "in_gds=c.gds"]);
        assert_eq!(a[5], "-rd");
        let table = a[6].strip_prefix("layers=").expect("layers variable");
        let got: Vec<(&str, Layer)> = table
            .split(',')
            .map(|e| {
                let (k, v) = e.split_once(':').expect("key:layer/datatype");
                let (x, y) = v.split_once('/').expect("layer/datatype");
                (k, Layer(x.parse().unwrap(), y.parse().unwrap()))
            })
            .collect();
        assert_eq!(got, l.named());
        assert_eq!(a.len(), 7);
        // DRC (the ORFS deck) gets no table
        assert_eq!(args(Path::new("d"), &[], None).len(), 3);
    }

    /// The deck names no layer number: every call that reads a layer
    /// (`input`, `labels`, `polygons`, `edges`, `texts`) takes a rule file
    /// key looked up in the table, at every place on a line, and no `n/m`
    /// or `n, m` number pair remains anywhere outside a string.
    #[test]
    fn deck_has_no_layer_numbers() {
        let keys = Rules::asap7().layers.named().map(|(k, _)| k);
        let mut calls = 0;
        for line in LVS_DECK.lines() {
            for f in ["input(", "labels(", "polygons(", "edges(", "texts("] {
                for (at, _) in line.match_indices(f) {
                    // a call, not the end of a longer name (e.g. `polygon_layer`)
                    let before = line[..at].chars().next_back();
                    if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                        continue;
                    }
                    let arg = line[at + f.len()..].split(')').next().unwrap_or("");
                    if arg.trim().is_empty() {
                        continue;
                    }
                    let key = arg
                        .strip_prefix("*layer.(\"")
                        .and_then(|k| k.strip_suffix('"'))
                        .unwrap_or_else(|| panic!("deck: {line:?} is not a table lookup"));
                    assert!(keys.contains(&key), "deck: {key} is no rule file key");
                    calls += 1;
                }
            }
            // number pairs outside strings: `17/0` or `17, 0`
            let code: String = line.split('"').step_by(2).collect();
            let b = code.as_bytes();
            let pair = (0..b.len()).any(|i| {
                b[i].is_ascii_digit() && {
                    let rest = code[i + 1..].trim_start_matches(|c: char| c.is_ascii_digit());
                    let rest = rest.trim_start();
                    (rest.starts_with('/') || rest.starts_with(','))
                        && rest[1..]
                            .trim_start()
                            .starts_with(|c: char| c.is_ascii_digit())
                }
            });
            assert!(!pair, "deck: number pair in {line:?}");
        }
        assert_eq!(calls, 25);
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
        // the ORFS deck writes M1.S.2 under a blank name ("  "): counted
        // as a cell violation like any other
        let blank = "<report-database><items><item><category>'  '</category></item>\
                     </items></report-database>";
        assert_eq!(cell_violations(&violations(blank)).get("  "), Some(&1));
    }
}

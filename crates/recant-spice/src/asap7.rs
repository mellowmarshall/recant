//! The ASAP7 INVx1 check for one device flavor and corner, on the tools
//! layout of `scripts/spice/setup.sh`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::calibration::{self, Shift};
use crate::compare::{self, LeakageCompare, Point};
use crate::deck::{Conditions, Dut, Tools};
use crate::{card, liberty, pex};

/// An ASAP7 threshold-voltage flavor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// Super-low Vt.
    Slvt,
    /// Low Vt.
    Lvt,
    /// Regular Vt.
    Rvt,
    /// The SRAM device.
    Sram,
}

impl Flavor {
    /// All flavors.
    pub const ALL: [Flavor; 4] = [Flavor::Slvt, Flavor::Lvt, Flavor::Rvt, Flavor::Sram];

    /// The Liberty name part (`SLVT`, `LVT`, `RVT`, `SRAM`).
    pub fn lib(self) -> &'static str {
        match self {
            Flavor::Slvt => "SLVT",
            Flavor::Lvt => "LVT",
            Flavor::Rvt => "RVT",
            Flavor::Sram => "SRAM",
        }
    }

    /// The cell and netlist suffix (`SL`, `L`, `R`, `SRAM`).
    pub fn suffix(self) -> &'static str {
        match self {
            Flavor::Slvt => "SL",
            Flavor::Lvt => "L",
            Flavor::Rvt => "R",
            Flavor::Sram => "SRAM",
        }
    }

    /// The NMOS and PMOS model names.
    pub fn models(self) -> (String, String) {
        let m = self.lib().to_ascii_lowercase();
        (format!("nmos_{m}"), format!("pmos_{m}"))
    }
}

/// One flavor at one corner: the converted cards, the Liberty cell and
/// conditions, and the PEX cell, ready to simulate.
#[derive(Debug, Clone)]
pub struct Case {
    tools_dir: PathBuf,
    flavor: Flavor,
    corner: String,
    cards: String,
    cell: liberty::Cell,
    rise: liberty::Waveform,
    fall: liberty::Waveform,
    /// The library's conditions.
    pub conditions: Conditions,
    dut: Dut,
}

static CARDS_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Simulator tools whose model card file is a temporary, calibrated copy;
/// dropping this removes the file.
#[derive(Debug)]
pub struct CalibratedTools {
    /// The tools; `tools.models` is the temporary card file.
    pub tools: Tools,
}

impl Drop for CalibratedTools {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.tools.models);
    }
}

/// The default tools directory, from `config/tools-dir` (the one source
/// the setup scripts read too).
const DEFAULT_TOOLS: &str = include_str!("../../../config/tools-dir");

/// The tools directory: `RECANT_TOOLS`, or the default in `config/tools-dir`.
pub fn tools_dir() -> PathBuf {
    std::env::var_os("RECANT_TOOLS")
        .map_or_else(|| PathBuf::from(DEFAULT_TOOLS.trim()), PathBuf::from)
}

fn read(p: PathBuf) -> Result<String, String> {
    std::fs::read_to_string(&p)
        .map_err(|e| format!("{}: {e} (run scripts/spice/setup.sh)", p.display()))
}

/// The INVBUF Liberty file of `flavor` at `corner` in the tools directory
/// `t`.
pub fn liberty_path(t: &Path, flavor: Flavor, corner: &str) -> PathBuf {
    t.join(format!(
        "asap7-lib/asap7sc7p5t_INVBUF_{}_{corner}_nldm_220122.lib",
        flavor.lib()
    ))
}

/// The converted cards of `corner` (`TT`, `FF` or `SS`).
pub fn cards(t: &Path, corner: &str) -> Result<String, String> {
    let valid = card::declared_params(&read(t.join("src/va/bsimcmg_parameters.include"))?);
    Ok(card::convert(
        &valid,
        &read(t.join(format!("src/asap7-models/7nm_{corner}_160803.pm")))?,
    )
    .lib)
}

impl Case {
    /// A stand-in [`Case`] from the committed LVT TT fixtures (no tools dir).
    pub fn sample(flavor: Flavor, corner: &str) -> Case {
        let lib = include_str!("../tests/data/invx1_lvt_tt.lib");
        let sp = include_str!("../tests/data/invx1_lvt_pex.sp");
        let name = "INVx1_ASAP7_75t_L";
        let cell = liberty::cell(lib, name).expect("fixture INVx1 cell");
        let wf = |n: &Option<String>| {
            liberty::driver_waveform(lib, n.as_deref().expect("driver")).expect("fixture waveform")
        };
        let (rise, fall) = (wf(&cell.driver_rise), wf(&cell.driver_fall));
        Case {
            tools_dir: PathBuf::new(),
            flavor,
            corner: corner.to_string(),
            cards: String::new(),
            conditions: compare::conditions(lib).expect("fixture conditions"),
            dut: Dut {
                netlist: pex::extract(sp, name).expect("fixture PEX"),
                name: name.to_string(),
                ports: ["0", "vdd", "a", "y"].map(String::from).to_vec(),
            },
            cell,
            rise,
            fall,
        }
    }

    /// Load `flavor` at `corner` (`TT`, `FF` or `SS`) from tools directory `t`.
    pub fn load(t: &Path, flavor: Flavor, corner: &str) -> Result<Case, String> {
        Case::load_with(t, flavor, corner, corner)
    }

    /// Load `flavor` with the Liberty file of `lib_corner` and the cards of
    /// `corner`: for a corner whose Liberty file is omitted (SRAM FF, where
    /// BSIM-CMG 111's 0 °C NMOS-off floor sits above Liberty's 18.3236 pW
    /// target; #16, #2098), whose shifts are then fitted at `lib_corner`.
    pub fn load_with(
        t: &Path,
        flavor: Flavor,
        lib_corner: &str,
        corner: &str,
    ) -> Result<Case, String> {
        let lib = read(liberty_path(t, flavor, lib_corner))?;
        let name = format!("INVx1_ASAP7_75t_{}", flavor.suffix());
        let cell = liberty::cell(&lib, &name).ok_or(format!("no {name} in the Liberty file"))?;
        let waveform = |n: &Option<String>| {
            n.as_deref()
                .and_then(|n| liberty::driver_waveform(&lib, n))
                .ok_or(format!("no driver waveform {n:?} for {name}"))
        };
        let (rise, fall) = (waveform(&cell.driver_rise)?, waveform(&cell.driver_fall)?);
        let netlist = pex::extract(
            &read(t.join(format!("asap7-lib/pex_{}.sp", flavor.suffix())))?,
            &name,
        )
        .ok_or(format!("no {name} in the PEX netlist"))?;
        Ok(Case {
            tools_dir: t.to_path_buf(),
            flavor,
            corner: corner.to_string(),
            cards: cards(t, corner)?,
            cell,
            rise,
            fall,
            conditions: compare::conditions(&lib)?,
            dut: Dut {
                netlist,
                name,
                ports: ["0", "vdd", "a", "y"].map(String::from).to_vec(),
            },
        })
    }

    /// The tools with this case's cards, `dvtshift` values `(nmos, pmos)`
    /// applied to the flavor's two models. The card file is unique to this
    /// process and call, and is removed when the result is dropped.
    pub fn tools(&self, shift: (f64, f64)) -> Result<CalibratedTools, String> {
        let (nm, pm) = self.flavor.models();
        let shifts = [
            Shift {
                model: &nm,
                dvtshift: shift.0,
            },
            Shift {
                model: &pm,
                dvtshift: shift.1,
            },
        ];
        let lib =
            calibration::apply(&self.cards, &shifts).ok_or("models missing from the cards")?;
        let path = std::env::temp_dir().join(format!(
            "recant-spice-{}-{}-{}-{}-{:e}-{:e}.lib",
            std::process::id(),
            CARDS_SEQ.fetch_add(1, Ordering::Relaxed),
            self.flavor.lib(),
            self.corner,
            shift.0,
            shift.1
        ));
        std::fs::write(&path, lib).map_err(|e| e.to_string())?;
        Ok(CalibratedTools {
            tools: Tools {
                ngspice: self.tools_dir.join("bin/ngspice"),
                lib_dir: self.tools_dir.join("prefix/usr/share/ngspice"),
                osdi: self.tools_dir.join("src/va/bsimcmg.osdi"),
                models: path,
            },
        })
    }

    fn with_tools<T>(
        &self,
        shift: (f64, f64),
        f: impl FnOnce(&Tools) -> Result<T, String>,
    ) -> Result<T, String> {
        f(&self.tools(shift)?.tools)
    }

    /// The flavor.
    pub fn flavor(&self) -> Flavor {
        self.flavor
    }

    /// The corner (`TT`, `FF` or `SS`).
    pub fn corner(&self) -> &str {
        &self.corner
    }

    /// The converted PEX netlist of the INVx1 cell (see [`pex::extract`]).
    pub fn extract(&self) -> &str {
        &self.dut.netlist
    }

    /// Leakage with `dvtshift` values `(nmos, pmos)`.
    pub fn leakage(&self, shift: (f64, f64)) -> Result<LeakageCompare, String> {
        self.with_tools(shift, |t| {
            compare::leakage(t, &self.dut, &self.conditions, &self.cell)
        })
    }

    /// The delay-table points `(i, j)` for `i` and `j` in `range`, with
    /// `dvtshift` values `(nmos, pmos)`.
    pub fn points(
        &self,
        shift: (f64, f64),
        range: std::ops::RangeInclusive<usize>,
    ) -> Result<Vec<Point>, String> {
        self.with_tools(shift, |t| {
            let mut out = Vec::new();
            for i in range.clone() {
                for j in range.clone() {
                    out.push(compare::delay_point(
                        t,
                        &self.dut,
                        &self.conditions,
                        &self.cell,
                        (&self.rise, &self.fall),
                        i,
                        j,
                    )?);
                }
            }
            Ok(out)
        })
    }

    /// The shifts that fit this case's own Liberty leakage (see
    /// [`calibration::fit`]).
    pub fn fit(&self) -> Result<(f64, f64), String> {
        let target = self.leakage((0.0, 0.0))?;
        calibration::fit((target.lib_in_low, target.lib_in_high), 0.002, |dn, dp| {
            let l = self.leakage((dn, dp))?;
            Ok((l.sim_in_low, l.sim_in_high))
        })
    }
}

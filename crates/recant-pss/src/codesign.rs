mod coil;
mod core;
mod report;

use crate::{Circuit, Result};
use coil::Coil;
use core::Core;
use recant_em3d::{Family, Geometry, ReferencePlane, optimize};
use recant_lab::RetryScreen;
pub(crate) use report::cli;
use serde_json::Value;
use std::{f64::consts::TAU, path::Path};

#[derive(Clone, Debug)]
#[doc = "A physical winding or one exact operating point from the certified catalog."]
pub enum CoilSource {
    #[doc = "Use the highest-Q qualified keep-out geometry, also when adding copper."]
    Qualified {
        #[doc = "EM3D fabrication family."]
        family: Family,
        #[doc = "Magnetic boundary below the winding."]
        plane: ReferencePlane,
    },
    #[doc = "Use the catalog loss model and magnetic boundary without extrapolation."]
    CertifiedInterfaceB {
        #[doc = "Exact Interface B catalog identifier."]
        id: String,
    },
    #[doc = "Evaluate a specified physical geometry."]
    Custom {
        #[doc = "Winding dimensions in metres."]
        geometry: Geometry,
        #[doc = "Magnetic boundary below the winding."]
        plane: ReferencePlane,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc = "Boundaries to evaluate for the qualified geometries."]
pub enum Planes {
    #[doc = "Magnetic keep-out."]
    KeepOut,
    #[doc = "Continuous 35 micrometre copper sheet."]
    Solid,
    #[doc = "Compare the same winding with and without the sheet."]
    Both,
}

#[derive(Debug)]
#[doc = "One driven-clock corner. Energies are fJ per core per four-phase clock."]
pub struct CornerEnergy {
    #[doc = "GF180 process corner."]
    pub corner: &'static str,
    #[doc = "Device temperature in degrees Celsius."]
    pub temp_c: i32,
    #[doc = "Successful output comparisons over the complete orbit."]
    pub bits: usize,
    #[doc = "Largest sampled bit deviation from the expected rail in volts."]
    pub rail_deviation_v: f64,
    #[doc = "Maximum adjacent clock skew from 90 degrees."]
    pub phase_err_deg: f64,
    #[doc = "Headroom below the five-degree quadrature limit."]
    pub phase_margin_deg: f64,
    #[doc = "Signed core power-balance residual in percent."]
    pub tellegen_pct: f64,
    #[doc = "Per-core effective capacitance at each drive port, in farads."]
    pub c_clk_f: [f64; 4],
    #[doc = "Additional lossless tuning capacitance per phase for the whole array in farads."]
    pub c_trim_f: [f64; 4],
    #[doc = "Net work at the logic ports."]
    pub e_core_fj: f64,
    #[doc = "Separate clock distribution loss, outside the core plus resonator boundary."]
    pub e_tree_fj: f64,
    #[doc = "Loss in the four resonators, including the tuning load."]
    pub e_tank_fj: f64,
    #[doc = "Core plus resonator dissipation. Excludes distribution and driver overhead."]
    pub e_total_fj: f64,
    #[doc = "Signed supply and clock work of the 2-word 140-MOS static CMOS Fredkin control (6 flip-flops)."]
    pub cmos_ref_fj: f64,
    #[doc = "Static CMOS work divided by core plus resonant tank work only (excludes oscillator driver and clock-tree distribution)."]
    pub system_advantage_x: f64,
}

#[derive(Debug)]
#[doc = "One physical resonator per clock phase, shared by a fixed array across corners."]
pub struct CodesignPoint {
    #[doc = "Requested winding or certified identifier."]
    pub source: CoilSource,
    #[doc = "Selected geometry for EM3D designs. Certified entries retain their catalog ID."]
    pub geometry: Option<Geometry>,
    #[doc = "Operating frequency in hertz."]
    pub f_hz: f64,
    #[doc = "Parallel port inductance including parasitics, in nanohenries."]
    pub l_eff_nh: f64,
    #[doc = "Effective unloaded port quality factor."]
    pub q_eff: f64,
    #[doc = "Self-resonance frequency in megahertz."]
    pub srf_mhz: f64,
    #[doc = "Incremental series plane loss in ohms, already included in Q."]
    pub r_plane_ohm: f64,
    #[doc = "External tuning capacitance per tank in farads, including all logic loads."]
    pub c_res_f: f64,
    #[doc = "Reactive RMS current at each tuned port in amperes. EM3D evaluates"]
    #[doc = "geometry at 10 mA winding current, without a new thermal solve at this drive."]
    pub i_reactive_rms_a: f64,
    #[doc = "Number of identical cores that fit on every phase in all three corners."]
    pub n_cores: u64,
    #[doc = "Peak AC energy summed over all four tuned tanks, per core in fJ."]
    pub e_stored_fj: f64,
    #[doc = "Corner results in TT, SS, FF order."]
    pub corners: Vec<CornerEnergy>,
}

#[derive(Debug)]
#[doc = "A single-frequency comparison with the same driven core for every winding."]
pub struct CodesignReport {
    #[doc = "Operating frequency in hertz."]
    pub f_hz: f64,
    #[doc = "Whether the CMOS reference was interpolated linearly in period."]
    pub cmos_interpolated: bool,
    #[doc = "Qualified geometries followed by exact-frequency certified entries."]
    pub points: Vec<CodesignPoint>,
    #[doc = "Catalog entries at other operating frequencies, with their certified hertz."]
    pub off_frequency: Vec<(String, f64)>,
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.
}

fn tank_loss(stored: f64, q: f64) -> f64 {
    TAU * stored / q
}

fn array_count(c_res_f: f64, largest: f64) -> Result<f64> {
    if !positive(c_res_f) || !positive(largest) || c_res_f < largest {
        return Err("tank cannot fit a representable positive core count".into());
    }
    let mut count = (c_res_f / largest).floor();
    if !(1.0..=9_007_199_254_740_991.).contains(&count) {
        return Err("tank cannot fit a representable positive core count".into());
    }
    if c_res_f - count * largest < 0. {
        if count > 1. {
            count -= 1.;
        } else {
            return Err("array load exceeds tank capacitance".into());
        }
    }
    if c_res_f - count * largest < 0. {
        return Err("array load exceeds tank capacitance".into());
    }
    Ok(count)
}

#[doc = "At resonance each phase needs C_res = 1/(omega² L_eff). With peak sine"]
#[doc = "amplitude A about the DC midpoint, E_stored = 4 C_res A²/(2 N) joules per core."]
#[doc = "E_loss = 2 pi E_stored/Q = 4 (A²/2) G/(f N) joules, G = omega C_res/Q."]
#[doc = "The parallel form accounts for shunt losses without adding the plane loss twice."]
fn couple(coil: Coil, c: &Circuit, cores: &[Core]) -> Result<CodesignPoint> {
    let c_res_f = ((TAU * c.hz).powi(2) * coil.l_eff_h).recip();
    let largest = cores.iter().flat_map(|v| v.c_clk_f).fold(0., f64::max);
    let count = array_count(c_res_f, largest)?;
    let peak = c.amplitudes().1;
    let i_reactive_rms_a = TAU * c.hz * c_res_f * peak / 2_f64.sqrt();
    let e_stored_fj = 4. * 0.5 * c_res_f * peak.powi(2) * 1e15 / count;
    let e_tank_fj = tank_loss(e_stored_fj, coil.q_eff);
    let l_eff_nh = coil.l_eff_h * 1e9;
    if ![l_eff_nh, c_res_f, i_reactive_rms_a, e_stored_fj, e_tank_fj]
        .into_iter()
        .all(positive)
    {
        return Err("invalid tank sizing or dissipation".into());
    }
    let mut corners = Vec::new();
    for v in cores {
        let e_total_fj = v.e_core_fj + e_tank_fj;
        let system_advantage_x = v.cmos_ref_fj / e_total_fj;
        if !positive(e_total_fj) || !positive(system_advantage_x) {
            return Err("invalid coupled energy".into());
        }
        let c_trim_f = v.c_clk_f.map(|load| c_res_f - count * load);
        if c_trim_f.iter().any(|&cap| !cap.is_finite() || cap < 0.) {
            return Err("array load exceeds tank capacitance".into());
        }
        corners.push(CornerEnergy {
            corner: v.name,
            temp_c: v.temp_c,
            bits: v.bits,
            rail_deviation_v: v.rail_deviation_v,
            phase_err_deg: v.phase_err_deg,
            phase_margin_deg: core::PHASE_LIMIT_DEG - v.phase_err_deg,
            tellegen_pct: v.tellegen_pct,
            c_clk_f: v.c_clk_f,
            c_trim_f,
            e_core_fj: v.e_core_fj,
            e_tree_fj: v.e_tree_fj,
            e_tank_fj,
            e_total_fj,
            cmos_ref_fj: v.cmos_ref_fj,
            system_advantage_x,
        });
    }
    Ok(CodesignPoint {
        source: coil.source,
        geometry: coil.geometry,
        f_hz: c.hz,
        l_eff_nh,
        q_eff: coil.q_eff,
        srf_mhz: coil.srf_hz / 1e6,
        r_plane_ohm: coil.r_plane_ohm,
        c_res_f,
        i_reactive_rms_a,
        n_cores: count as u64,
        e_stored_fj,
        corners,
    })
}

fn screen_qualified(
    lab: Option<&RetryScreen>,
    cell: &Circuit,
    planes: Planes,
) -> Result<Vec<CoilSource>> {
    let mut qualified = Vec::new();
    for family in [Family::Air, Family::Pcb, Family::Package] {
        let solid = ReferencePlane::SolidCopper {
            height_m: if family == Family::Package {
                250e-6
            } else {
                1.6e-3
            },
            thickness_m: 35e-6,
        };
        let keep = ReferencePlane::KeepOut;
        let boundaries = match planes {
            Planes::KeepOut => &[keep][..],
            Planes::Solid => &[solid][..],
            Planes::Both => &[keep, solid][..],
        };
        for &plane in boundaries {
            let source = CoilSource::Qualified { family, plane };
            if !core::point_blocked(lab, cell, &source)? {
                qualified.push(source);
            }
        }
    }
    Ok(qualified)
}

struct CertifiedCatalog {
    entries: Vec<Value>,
    off_frequency: Vec<(String, f64)>,
}

fn screen_certified(lab: Option<&RetryScreen>, cell: &Circuit) -> Result<CertifiedCatalog> {
    let mut entries = Vec::new();
    let mut off_frequency = Vec::new();
    for entry in coil::catalog()? {
        let freq = entry["f_hz"]
            .as_f64()
            .ok_or("missing certified frequency")?;
        let id = entry["id"].as_str().ok_or("missing Interface B id")?;
        if freq == cell.hz {
            let source = CoilSource::CertifiedInterfaceB { id: id.into() };
            if !core::point_blocked(lab, cell, &source)? {
                entries.push(entry);
            }
        } else {
            off_frequency.push((id.into(), freq));
        }
    }
    Ok(CertifiedCatalog {
        entries,
        off_frequency,
    })
}

#[doc = "Screen the baseline, evaluate one coil and solve the three GF180 corners."]
#[doc = "The workspace must contain the 48-interval discovery tables. A supplied lab"]
#[doc = "directory must contain a readable lab.db. Otherwise use the workspace database if present."]
pub fn evaluate_coupled(
    workspace: &Path,
    f_hz: f64,
    source: CoilSource,
    lab_root: Option<&Path>,
) -> Result<CodesignPoint> {
    let (mut cell, lab) = core::screen(workspace, f_hz, lab_root)?;
    if core::point_blocked(lab.as_ref(), &cell, &source)? {
        let (family, plane) = source.screen_labels();
        return Err(format!("lab screening blocked {family} {plane}"));
    }
    let coil = match &source {
        CoilSource::CertifiedInterfaceB { id } => {
            let entries = coil::catalog()?;
            let entry = entries
                .iter()
                .find(|v| v["id"] == *id)
                .ok_or("unknown Interface B id")?;
            Coil::certified(entry, f_hz)?
        }
        CoilSource::Qualified { .. } => Coil::physical(source, &optimize(f_hz)?, f_hz)?,
        CoilSource::Custom { .. } => Coil::physical(source, &[], f_hz)?,
    };
    let cores = core::solve(workspace, &mut cell)?;
    couple(coil, &cell, &cores)
}

#[doc = "Compare qualified air, PCB and package coils and all matching Interface B entries."]
#[doc = "The air winding and PCB use 1.6 mm clearance. The package uses 250 micrometres."]
#[doc = "Workspace and retry screening follow evaluate_coupled."]
pub fn run_codesign(
    workspace: &Path,
    f_hz: f64,
    planes: Planes,
    lab_root: Option<&Path>,
) -> Result<CodesignReport> {
    let (mut cell, lab) = core::screen(workspace, f_hz, lab_root)?;
    let qualified = screen_qualified(lab.as_ref(), &cell, planes)?;
    let pre_certified = if qualified.is_empty() {
        let catalog = screen_certified(lab.as_ref(), &cell)?;
        if catalog.entries.is_empty() {
            return Err("lab screening blocked all codesign points".into());
        }
        Some(catalog)
    } else {
        None
    };
    let cores = core::solve(workspace, &mut cell)?;
    let catalog = match pre_certified {
        Some(found) => found,
        None => screen_certified(lab.as_ref(), &cell)?,
    };
    let grid = if qualified.is_empty() {
        Vec::new()
    } else {
        optimize(f_hz)?
    };
    let mut points = Vec::new();
    for source in qualified {
        let (family, plane) = source.screen_labels();
        let coil =
            Coil::physical(source, &grid, f_hz).map_err(|e| format!("{family} {plane}: {e}"))?;
        points.push(couple(coil, &cell, &cores)?);
    }
    for entry in catalog.entries {
        points.push(couple(Coil::certified(&entry, f_hz)?, &cell, &cores)?);
    }
    Ok(CodesignReport {
        f_hz,
        cmos_interpolated: core::reference(f_hz)?.1,
        points,
        off_frequency: catalog.off_frequency,
    })
}

#[cfg(test)]
mod tests;

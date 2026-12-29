#![doc = "TSV serialization and fail-closed parsing for slow-ramp adiabatic cell characterization libraries."]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::asta_char::{
    AdiabaticCharLib, CellCharTable, ClockWaveform, ProcessCorner, SlowRampSample, TechNode,
};
use crate::r4lal::R4lalCellKind;

#[doc = "Serialize a characterization library to deterministic TSV with provenance and waveform headers."]
pub fn char_lib_to_tsv(lib: &AdiabaticCharLib) -> String {
    let mut out = format!(
        "# provenance: {}\n# waveform: {}\ncell\tcorner\tt_setup_s\tt_hold_s\tvdd_v\ttemp_c\tt_ramp_s\tr_on_ohm\tc_eff_data0_f\tc_eff_data1_f\tleakage_w\te_adiab_j\te_nonadiab_j\n",
        lib.provenance,
        lib.waveform.as_str()
    );
    for ((kind, corner), tbl) in &lib.tables {
        for s in &tbl.samples {
            let _ = writeln!(
                out,
                "{}\t{}\t{:.6e}\t{:.6e}\t{:.4}\t{:.2}\t{:.6e}\t{:.6e}\t{:.6e}\t{:.6e}\t{:.6e}\t{:.6e}\t{:.6e}",
                kind.cell_name(),
                corner.as_str(),
                tbl.t_setup_s,
                tbl.t_hold_s,
                s.vdd_v,
                s.temp_c,
                s.t_ramp_s,
                s.r_on_ohm,
                s.c_eff_data0_f,
                s.c_eff_data1_f,
                s.leakage_w,
                s.e_adiab_j,
                s.e_nonadiab_j
            );
        }
    }
    out
}

fn claims_silicon_provenance(prov: &str) -> bool {
    let up = prov.trim().to_ascii_uppercase();
    up.contains("[S]")
        || up.contains("MEASURED_SILICON")
        || up.contains("SPICE_MEASURED")
        || up.contains("ENGINE1_JSON")
}

#[doc = "Parse a slow-ramp characterization library from TSV rows, preventing analytical `[I]` provenance laundering."]
pub fn char_lib_from_tsv(
    node: TechNode,
    provenance: &str,
    tsv: &str,
) -> Result<AdiabaticCharLib, String> {
    let req_prov = provenance.trim();
    if req_prov.is_empty() {
        return Err("characterization TSV requires non-empty provenance".into());
    }
    let mut header_prov: Option<String> = None;
    let mut waveform = ClockWaveform::Trapezoid;
    let mut tables: BTreeMap<(R4lalCellKind, ProcessCorner), CellCharTable> = BTreeMap::new();

    for (line_no, raw) in tsv.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("cell\t") {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            let meta = rest.trim();
            if let Some(p) = meta.strip_prefix("provenance:") {
                if header_prov.replace(p.trim().to_string()).is_some() {
                    return Err("duplicate TSV # provenance header".into());
                }
            } else if let Some(w) = meta.strip_prefix("waveform:") {
                waveform = ClockWaveform::parse(w.trim())?;
            }
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 13 {
            return Err(format!(
                "line {}: expected 13 TSV columns, got {}",
                line_no + 1,
                cols.len()
            ));
        }
        let kind = R4lalCellKind::ALL
            .into_iter()
            .find(|k| k.cell_name() == cols[0])
            .ok_or_else(|| format!("line {}: unknown cell {:?}", line_no + 1, cols[0]))?;
        let corner = ProcessCorner::parse(cols[1])?;
        let p = |idx: usize| -> Result<f64, String> {
            cols[idx]
                .parse::<f64>()
                .map_err(|e| format!("line {} col {}: {e}", line_no + 1, idx + 1))
        };
        let t_setup_s = p(2)?;
        let t_hold_s = p(3)?;
        if !t_setup_s.is_finite() || t_setup_s < 0.0 || !t_hold_s.is_finite() || t_hold_s < 0.0 {
            return Err(format!(
                "line {}: invalid t_setup_s={t_setup_s} or t_hold_s={t_hold_s}",
                line_no + 1
            ));
        }
        let sample = SlowRampSample {
            vdd_v: p(4)?,
            temp_c: p(5)?,
            t_ramp_s: p(6)?,
            r_on_ohm: p(7)?,
            c_eff_data0_f: p(8)?,
            c_eff_data1_f: p(9)?,
            leakage_w: p(10)?,
            e_adiab_j: p(11)?,
            e_nonadiab_j: p(12)?,
        };
        sample.validate(node)?;
        if let Some(existing) = tables.get_mut(&(kind, corner)) {
            if (existing.t_setup_s - t_setup_s).abs() > 1e-18
                || (existing.t_hold_s - t_hold_s).abs() > 1e-18
            {
                return Err(format!(
                    "line {}: conflicting t_setup_s/t_hold_s for {} ({})",
                    line_no + 1,
                    kind.cell_name(),
                    corner.as_str()
                ));
            }
            existing.samples.push(sample);
        } else {
            tables.insert(
                (kind, corner),
                CellCharTable {
                    node,
                    kind,
                    corner,
                    t_setup_s,
                    t_hold_s,
                    samples: vec![sample],
                },
            );
        }
    }

    if claims_silicon_provenance(req_prov) {
        match header_prov.as_deref() {
            Some(hp)
                if hp.trim().to_ascii_uppercase().starts_with("[S]")
                    && !hp.to_ascii_uppercase().contains("[I]")
                    && !hp.to_ascii_uppercase().contains("ANALYTICAL") => {}
            Some(hp) => {
                return Err(format!(
                    "cannot upgrade non-[S] TSV provenance {hp:?} to {req_prov:?}"
                ));
            }
            None => {
                return Err(format!(
                    "cannot assign silicon provenance {req_prov:?} to TSV without # provenance: [S] header"
                ));
            }
        }
    }
    let lib = AdiabaticCharLib {
        node,
        waveform,
        provenance: req_prov.to_string(),
        tables,
    };
    lib.validate()?;
    Ok(lib)
}

#![doc = "Fail-closed structural, resource-cap, dual-rail, and parallel-hazard validator for Clements MZI meshes."]

use super::{
    MAX_VIZ_ABSORBERS, MAX_VIZ_COLUMNS, MAX_VIZ_MZIS, MAX_VIZ_WAVEGUIDES, OpticalMeshSpec,
    WaveguideRole,
};

pub(super) fn validate_spec(spec: &OpticalMeshSpec) -> Result<(), String> {
    let s = &spec.summary;
    if spec.width == 0 || spec.width > 32 {
        return Err(format!(
            "{}: width {} out of range 1..=32",
            spec.name, spec.width
        ));
    }
    if spec.waveguides.is_empty()
        || !spec.waveguides.len().is_multiple_of(2)
        || spec.waveguides.len() > MAX_VIZ_WAVEGUIDES
    {
        return Err(format!(
            "{}: waveguide count {} must be a positive even dual-rail count <= {MAX_VIZ_WAVEGUIDES}",
            spec.name,
            spec.waveguides.len()
        ));
    }
    if spec.waveguides.len() != s.waveguide_count {
        return Err(format!(
            "{}: waveguide track len {} disagrees with summary waveguide_count {}",
            spec.name,
            spec.waveguides.len(),
            s.waveguide_count
        ));
    }
    if !s.data_waveguides.is_multiple_of(2) || !s.ancilla_waveguides.is_multiple_of(2) {
        return Err(format!(
            "{}: data_waveguides ({}) and ancilla_waveguides ({}) must both be even dual-rail counts",
            spec.name, s.data_waveguides, s.ancilla_waveguides
        ));
    }
    if s.data_waveguides.checked_add(s.ancilla_waveguides) != Some(s.waveguide_count) {
        return Err(format!(
            "{}: data_waveguides ({}) + ancilla_waveguides ({}) != waveguide_count ({})",
            spec.name, s.data_waveguides, s.ancilla_waveguides, s.waveguide_count
        ));
    }
    if s.mzi_count > MAX_VIZ_MZIS || s.mzi_count.checked_mul(2) != Some(s.phase_shifter_count) {
        return Err(format!(
            "{}: invalid MZI ({}) / phase_shifter ({}) counts",
            spec.name, s.mzi_count, s.phase_shifter_count
        ));
    }
    if spec.columns.len() > MAX_VIZ_COLUMNS {
        return Err(format!(
            "{}: column count {} exceeds limit {MAX_VIZ_COLUMNS}",
            spec.name,
            spec.columns.len()
        ));
    }
    if s.oeo_absorptions > MAX_VIZ_ABSORBERS {
        return Err(format!(
            "{}: oeo_absorptions {} exceeds limit {MAX_VIZ_ABSORBERS}",
            spec.name, s.oeo_absorptions
        ));
    }
    if !s.insertion_loss_db.is_finite()
        || s.insertion_loss_db < 0.0
        || !s.waveguide_propagation_db.is_finite()
        || s.waveguide_propagation_db < 0.0
    {
        return Err(format!(
            "{}: optical loss metrics must be finite and non-negative",
            spec.name
        ));
    }
    let total_bits = spec.waveguides.len() / 2;
    let (mut actual_data, mut actual_ancilla) = (0usize, 0usize);
    for (idx, wg) in spec.waveguides.iter().enumerate() {
        if wg.rail != idx || wg.bit != idx / 2 || usize::from(wg.rail_in_bit) != idx % 2 {
            return Err(format!(
                "{}: waveguide track {idx} has inconsistent rail/bit metadata ({wg:?})",
                spec.name
            ));
        }
        match wg.role {
            WaveguideRole::Data => actual_data += 1,
            WaveguideRole::Ancilla => actual_ancilla += 1,
        }
    }
    for (bit, pair) in spec.waveguides.as_chunks::<2>().0.iter().enumerate() {
        if pair[0].role != pair[1].role {
            return Err(format!(
                "{}: dual-rail bit {bit} splits roles ({:?} vs {:?})",
                spec.name, pair[0].role, pair[1].role
            ));
        }
    }
    if actual_data != s.data_waveguides || actual_ancilla != s.ancilla_waveguides {
        return Err(format!(
            "{}: track roles (data={actual_data}, ancilla={actual_ancilla}) disagree with summary ({}, {})",
            spec.name, s.data_waveguides, s.ancilla_waveguides
        ));
    }
    let mut actual_mzis = 0usize;
    let mut actual_absorbers = 0usize;
    let mut actual_depth = 0usize;
    for (col_idx, col) in spec.columns.iter().enumerate() {
        if col.index != col_idx {
            return Err(format!(
                "{}: column at position {col_idx} has mismatched index {}",
                spec.name, col.index
            ));
        }
        if !col.mzis.is_empty() {
            actual_depth += 1;
        }
        let mut used_rails = vec![false; spec.waveguides.len()];
        let mut written_bits = vec![false; total_bits];
        let mut control_bits = vec![false; total_bits];
        for mzi in &col.mzis {
            actual_mzis += 1;
            if actual_mzis > MAX_VIZ_MZIS {
                return Err(format!(
                    "{}: total MZIs exceeded limit {MAX_VIZ_MZIS}",
                    spec.name
                ));
            }
            if mzi.column != col_idx {
                return Err(format!(
                    "{}: MZI in column {col_idx} carries mismatched column {}",
                    spec.name, mzi.column
                ));
            }
            if mzi.rail_a >= mzi.rail_b || mzi.rail_b >= spec.waveguides.len() {
                return Err(format!(
                    "{}: MZI rails ({}, {}) invalid for {} waveguides",
                    spec.name,
                    mzi.rail_a,
                    mzi.rail_b,
                    spec.waveguides.len()
                ));
            }
            if !mzi.theta.is_finite() || !mzi.phi.is_finite() {
                return Err(format!(
                    "{}: MZI in column {col_idx} has non-finite phase angles ({}, {})",
                    spec.name, mzi.theta, mzi.phi
                ));
            }
            if let Some(ctrl) = mzi.control {
                if ctrl >= total_bits {
                    return Err(format!(
                        "{}: MZI control bit {ctrl} out of range (0..{total_bits})",
                        spec.name
                    ));
                }
                if ctrl == mzi.rail_a / 2 || ctrl == mzi.rail_b / 2 {
                    return Err(format!(
                        "{}: MZI control bit {ctrl} aliases coupled rails ({}, {})",
                        spec.name, mzi.rail_a, mzi.rail_b
                    ));
                }
                control_bits[ctrl] = true;
            }
            if used_rails[mzi.rail_a] || used_rails[mzi.rail_b] {
                return Err(format!(
                    "{}: column {col_idx} reuses a coupled rail ({}, {})",
                    spec.name, mzi.rail_a, mzi.rail_b
                ));
            }
            used_rails[mzi.rail_a] = true;
            used_rails[mzi.rail_b] = true;
            written_bits[mzi.rail_a / 2] = true;
            written_bits[mzi.rail_b / 2] = true;
        }
        for abs in &col.absorbers {
            actual_absorbers += 1;
            if actual_absorbers > MAX_VIZ_ABSORBERS {
                return Err(format!(
                    "{}: total absorbers exceeded limit {MAX_VIZ_ABSORBERS}",
                    spec.name
                ));
            }
            if abs.column != col_idx || abs.bit >= total_bits {
                return Err(format!(
                    "{}: absorber ({abs:?}) invalid for column {col_idx} / {total_bits} bits",
                    spec.name
                ));
            }
            let (r0, r1) = (2 * abs.bit, 2 * abs.bit + 1);
            if used_rails[r0] || used_rails[r1] {
                return Err(format!(
                    "{}: column {col_idx} absorber bit {} collides with active rail",
                    spec.name, abs.bit
                ));
            }
            used_rails[r0] = true;
            used_rails[r1] = true;
            written_bits[abs.bit] = true;
        }
        for (bit, (&w, &c)) in written_bits.iter().zip(&control_bits).enumerate() {
            if w && c {
                return Err(format!(
                    "{}: column {col_idx} has parallel control-vs-write/absorb hazard on bit {bit}",
                    spec.name
                ));
            }
        }
    }
    if actual_mzis != s.mzi_count {
        return Err(format!(
            "{}: column MZI count {actual_mzis} disagrees with summary mzi_count {}",
            spec.name, s.mzi_count
        ));
    }
    if actual_absorbers != s.oeo_absorptions {
        return Err(format!(
            "{}: column absorber count {actual_absorbers} disagrees with summary oeo_absorptions {}",
            spec.name, s.oeo_absorptions
        ));
    }
    if actual_depth != s.optical_depth {
        return Err(format!(
            "{}: non-empty MZI column depth {actual_depth} disagrees with summary optical_depth {}",
            spec.name, s.optical_depth
        ));
    }
    Ok(())
}

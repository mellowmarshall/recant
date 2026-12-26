#![doc = "Parser for `recant-netlist`'s deterministic textual `ClementsMesh::render_mesh` format."]

use super::{
    MAX_VIZ_ABSORBERS, MAX_VIZ_COLUMNS, MAX_VIZ_MZIS, MAX_VIZ_WAVEGUIDES, MZI_PITCH_CM,
    OpticalAbsorber, OpticalColumn, OpticalMeshSpec, OpticalMeshSummary, OpticalMziCell,
    OpticalMziKind, WAVEGUIDE_LOSS_DB_PER_CM, WaveguideRole, WaveguideTrack,
};

fn parse_kv_usize(tok: &str, key: &str) -> Result<usize, String> {
    let val = tok
        .strip_prefix(key)
        .and_then(|s| s.strip_prefix('='))
        .ok_or_else(|| format!("expected `{key}=...`, got `{tok}`"))?;
    val.parse::<usize>()
        .map_err(|_| format!("invalid usize for `{key}`: `{val}`"))
}

fn parse_kv_f64(tok: &str, key: &str) -> Result<f64, String> {
    let val = tok
        .strip_prefix(key)
        .and_then(|s| s.strip_prefix('='))
        .ok_or_else(|| format!("expected `{key}=...`, got `{tok}`"))?;
    val.parse::<f64>()
        .map_err(|_| format!("invalid f64 for `{key}`: `{val}`"))
}

fn parse_rails(tok: &str) -> Result<(usize, usize), String> {
    let inner = tok
        .strip_prefix("rails=(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| format!("expected `rails=(a,b)`, got `{tok}`"))?;
    let (a, b) = inner
        .split_once(',')
        .ok_or_else(|| format!("expected comma in `{tok}`"))?;
    let ra = a
        .parse::<usize>()
        .map_err(|_| format!("bad rail_a `{a}`"))?;
    let rb = b
        .parse::<usize>()
        .map_err(|_| format!("bad rail_b `{b}`"))?;
    Ok((ra, rb))
}

pub(super) fn parse_mesh_netlist(text: &str) -> Result<OpticalMeshSpec, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().ok_or("empty optical mesh netlist")?;
    let name = first
        .strip_prefix("clements_mesh ")
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("expected `clements_mesh <name>`, got `{first}`"))?
        .to_string();
    let meta = lines.next().ok_or("missing optical mesh header metrics")?;
    let tokens: Vec<&str> = meta.split_whitespace().collect();
    if tokens.len() != 22 {
        return Err(format!(
            "expected 11 key-value metric pairs in mesh header, got {} tokens",
            tokens.len()
        ));
    }
    let pair_usize = |idx: usize, key: &str| -> Result<usize, String> {
        if tokens[idx] != key {
            return Err(format!(
                "expected header key `{key}`, got `{}`",
                tokens[idx]
            ));
        }
        tokens[idx + 1]
            .parse::<usize>()
            .map_err(|_| format!("invalid usize for `{key}`: {}", tokens[idx + 1]))
    };
    let pair_f64 = |idx: usize, key: &str| -> Result<f64, String> {
        if tokens[idx] != key {
            return Err(format!(
                "expected header key `{key}`, got `{}`",
                tokens[idx]
            ));
        }
        tokens[idx + 1]
            .parse::<f64>()
            .map_err(|_| format!("invalid f64 for `{key}`: {}", tokens[idx + 1]))
    };
    let width = pair_usize(0, "width")?;
    let waveguide_count = pair_usize(2, "waveguides")?;
    let data_waveguides = pair_usize(4, "data_waveguides")?;
    let ancilla_waveguides = pair_usize(6, "ancilla_waveguides")?;
    let mzi_count = pair_usize(8, "mzis")?;
    let phase_shifter_count = pair_usize(10, "phase_shifters")?;
    let optical_depth = pair_usize(12, "optical_depth")?;
    let crossing_count = pair_usize(14, "crossings")?;
    let insertion_loss_db = pair_f64(16, "insertion_loss_db")?;
    let garbage_bits = pair_usize(18, "garbage_bits")?;
    let oeo_absorptions = pair_usize(20, "oeo_absorptions")?;

    if waveguide_count == 0
        || !waveguide_count.is_multiple_of(2)
        || waveguide_count > MAX_VIZ_WAVEGUIDES
    {
        return Err(format!(
            "waveguide count {waveguide_count} out of range (even 2..={MAX_VIZ_WAVEGUIDES})"
        ));
    }
    if mzi_count > MAX_VIZ_MZIS {
        return Err(format!(
            "MZI count {mzi_count} exceeds limit {MAX_VIZ_MZIS}"
        ));
    }
    if optical_depth > MAX_VIZ_COLUMNS {
        return Err(format!(
            "optical depth {optical_depth} exceeds limit {MAX_VIZ_COLUMNS}"
        ));
    }
    if oeo_absorptions > MAX_VIZ_ABSORBERS {
        return Err(format!(
            "oeo_absorptions {oeo_absorptions} exceeds limit {MAX_VIZ_ABSORBERS}"
        ));
    }

    let total_bits = waveguide_count / 2;
    let mut columns: Vec<OpticalColumn> = Vec::new();
    let mut expected_col_counts: Vec<(usize, usize)> = Vec::new();
    let mut parsed_mzis = 0usize;
    let mut parsed_absorbers = 0usize;

    for line in lines {
        if let Some(rest) = line.strip_prefix("column ") {
            if columns.len() >= MAX_VIZ_COLUMNS {
                return Err(format!("column count exceeded limit {MAX_VIZ_COLUMNS}"));
            }
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 4 {
                return Err(format!("malformed column line: `{line}`"));
            }
            let index = parts[0]
                .parse::<usize>()
                .map_err(|_| format!("bad column index: `{}`", parts[0]))?;
            let exp_mzis = parse_kv_usize(parts[1], "mzis")?;
            let exp_abs = parse_kv_usize(parts[2], "absorbers")?;
            let crossings = parse_kv_usize(parts[3], "crossings")?;
            expected_col_counts.push((exp_mzis, exp_abs));
            columns.push(OpticalColumn {
                index,
                mzis: Vec::new(),
                absorbers: Vec::new(),
                crossings,
            });
        } else if let Some(rest) = line.strip_prefix("mzi ") {
            if parsed_mzis >= MAX_VIZ_MZIS {
                return Err(format!("parsed MZI count exceeded limit {MAX_VIZ_MZIS}"));
            }
            let col = columns
                .last_mut()
                .ok_or("`mzi` line appeared before any `column`")?;
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 5 {
                return Err(format!("malformed mzi line: `{line}`"));
            }
            let kind = OpticalMziKind::parse(parts[0])
                .ok_or_else(|| format!("unknown MZI kind `{}`", parts[0]))?;
            let (rail_a, rail_b) = parse_rails(parts[1])?;
            let ctrl_raw = parts[2]
                .strip_prefix("ctrl=")
                .ok_or_else(|| format!("expected ctrl=..., got `{}`", parts[2]))?;
            let control = if ctrl_raw == "none" {
                None
            } else {
                Some(
                    ctrl_raw
                        .parse::<usize>()
                        .map_err(|_| format!("bad ctrl bit `{ctrl_raw}`"))?,
                )
            };
            let theta = parse_kv_f64(parts[3], "theta")?;
            let phi = parse_kv_f64(parts[4], "phi")?;
            let column = col.index;
            col.mzis.push(OpticalMziCell {
                column,
                rail_a,
                rail_b,
                control,
                theta,
                phi,
                kind,
            });
            parsed_mzis += 1;
        } else if let Some(rest) = line.strip_prefix("oeo_absorb ") {
            if parsed_absorbers >= MAX_VIZ_ABSORBERS {
                return Err(format!(
                    "parsed absorber count exceeded limit {MAX_VIZ_ABSORBERS}"
                ));
            }
            let col = columns
                .last_mut()
                .ok_or("`oeo_absorb` line appeared before any `column`")?;
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 2 {
                return Err(format!("malformed oeo_absorb line: `{line}`"));
            }
            let bit = parse_kv_usize(parts[0], "bit")?;
            if bit >= total_bits {
                return Err(format!(
                    "oeo_absorb bit={bit} out of range (0..{total_bits})"
                ));
            }
            let (r0, r1) = parse_rails(parts[1])?;
            let want_r0 = bit
                .checked_mul(2)
                .ok_or_else(|| format!("oeo_absorb bit={bit} rail index overflow"))?;
            let want_r1 = want_r0
                .checked_add(1)
                .ok_or_else(|| format!("oeo_absorb bit={bit} rail index overflow"))?;
            if r0 != want_r0 || r1 != want_r1 {
                return Err(format!(
                    "oeo_absorb bit={bit} rails=({r0},{r1}) must match ({want_r0},{want_r1})"
                ));
            }
            let column = col.index;
            col.absorbers.push(OpticalAbsorber { column, bit });
            parsed_absorbers += 1;
        } else {
            return Err(format!("unexpected mesh netlist line: `{line}`"));
        }
    }
    for (col, &(exp_mzis, exp_abs)) in columns.iter().zip(&expected_col_counts) {
        if col.mzis.len() != exp_mzis || col.absorbers.len() != exp_abs {
            return Err(format!(
                "column {} declared mzis={exp_mzis} absorbers={exp_abs}, got {} and {}",
                col.index,
                col.mzis.len(),
                col.absorbers.len()
            ));
        }
    }
    let mut waveguides = Vec::with_capacity(waveguide_count);
    for rail in 0..waveguide_count {
        let bit = rail / 2;
        let rail_in_bit = (rail % 2) as u8;
        let role = if rail < data_waveguides {
            WaveguideRole::Data
        } else {
            WaveguideRole::Ancilla
        };
        let prefix = match role {
            WaveguideRole::Data => "d",
            WaveguideRole::Ancilla => "a",
        };
        let label = format!("{prefix}[{bit}] |{rail_in_bit}>");
        waveguides.push(WaveguideTrack {
            rail,
            bit,
            rail_in_bit,
            role,
            label,
        });
    }
    let waveguide_propagation_db = (optical_depth as f64) * MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM;
    let spec = OpticalMeshSpec {
        name,
        width,
        waveguides,
        columns,
        summary: OpticalMeshSummary {
            waveguide_count,
            data_waveguides,
            ancilla_waveguides,
            mzi_count,
            phase_shifter_count,
            optical_depth,
            crossing_count,
            waveguide_propagation_db,
            insertion_loss_db,
            garbage_bits,
            oeo_absorptions,
        },
    };
    spec.validate()?;
    Ok(spec)
}

#![doc = "ASAP Clements rectangular MZI column scheduler and silicon-photonics loss model."]

use std::f64::consts::{FRAC_PI_2, PI};

use super::{
    CROSSING_LOSS_DB, MAX_VIZ_ABSORBERS, MAX_VIZ_COLUMNS, MAX_VIZ_MZIS, MZI_LOSS_DB, MZI_PITCH_CM,
    OpticalAbsorber, OpticalColumn, OpticalMeshSpec, OpticalMeshSummary, OpticalMziCell,
    OpticalMziKind, WAVEGUIDE_LOSS_DB_PER_CM, WaveguideRole, WaveguideTrack,
};

#[derive(Clone, Copy)]
pub(super) enum GateOp {
    Not(usize),
    Swap(usize, usize),
    Cnot(usize, usize),
    Toffoli(usize, usize, usize),
    Absorb(usize),
}

pub(super) struct GateProgram {
    pub(super) vars: Vec<String>,
    pub(super) width: usize,
    pub(super) zero_vars: Vec<usize>,
    pub(super) total_bits: usize,
    pub(super) gates: Vec<GateOp>,
}

struct Scheduler {
    avail_write: Vec<usize>,
    avail_read: Vec<usize>,
    bit_crossings: Vec<usize>,
    columns: Vec<OpticalColumn>,
    mzi_count: usize,
    oeo_absorptions: usize,
}

impl Scheduler {
    fn new(total_bits: usize) -> Self {
        Self {
            avail_write: vec![0; total_bits],
            avail_read: vec![0; total_bits],
            bit_crossings: vec![0; total_bits],
            columns: Vec::new(),
            mzi_count: 0,
            oeo_absorptions: 0,
        }
    }

    fn ensure_col(&mut self, idx: usize) -> Result<&mut OpticalColumn, String> {
        if idx >= MAX_VIZ_COLUMNS {
            return Err(format!("optical mesh exceeded {MAX_VIZ_COLUMNS} columns"));
        }
        while self.columns.len() <= idx {
            let c = self.columns.len();
            self.columns.push(OpticalColumn {
                index: c,
                mzis: Vec::new(),
                absorbers: Vec::new(),
                crossings: 0,
            });
        }
        Ok(&mut self.columns[idx])
    }

    fn push_single(
        &mut self,
        target: usize,
        control: Option<usize>,
        theta: f64,
        phi: f64,
        kind: OpticalMziKind,
    ) -> Result<(), String> {
        let mut col = self.avail_write[target].max(self.avail_read[target]);
        if let Some(c) = control {
            col = col.max(self.avail_write[c]);
        }
        self.mzi_count += 1;
        if self.mzi_count > MAX_VIZ_MZIS {
            return Err(format!("optical mesh exceeded {MAX_VIZ_MZIS} MZIs"));
        }
        self.ensure_col(col)?.mzis.push(OpticalMziCell {
            column: col,
            rail_a: 2 * target,
            rail_b: 2 * target + 1,
            control,
            theta,
            phi,
            kind,
        });
        self.avail_write[target] = col + 1;
        if let Some(c) = control {
            self.avail_read[c] = self.avail_read[c].max(col + 1);
        }
        Ok(())
    }

    fn push_swap(&mut self, a: usize, b: usize) -> Result<(), String> {
        let col = self.avail_write[a]
            .max(self.avail_read[a])
            .max(self.avail_write[b])
            .max(self.avail_read[b]);
        self.mzi_count += 2;
        if self.mzi_count > MAX_VIZ_MZIS {
            return Err(format!("optical mesh exceeded {MAX_VIZ_MZIS} MZIs"));
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let path_crossings = 4 * (hi - lo) - 2;
        let slot = self.ensure_col(col)?;
        slot.mzis.push(OpticalMziCell {
            column: col,
            rail_a: 2 * lo,
            rail_b: 2 * hi,
            control: None,
            theta: PI,
            phi: 0.0,
            kind: OpticalMziKind::Swap,
        });
        slot.mzis.push(OpticalMziCell {
            column: col,
            rail_a: 2 * lo + 1,
            rail_b: 2 * hi + 1,
            control: None,
            theta: PI,
            phi: 0.0,
            kind: OpticalMziKind::Swap,
        });
        slot.crossings = slot.crossings.max(path_crossings);
        self.bit_crossings[a] += path_crossings;
        self.bit_crossings[b] += path_crossings;
        self.avail_write[a] = col + 1;
        self.avail_write[b] = col + 1;
        Ok(())
    }

    fn push_absorb(&mut self, t: usize) -> Result<(), String> {
        if self.oeo_absorptions >= MAX_VIZ_ABSORBERS {
            return Err(format!(
                "optical mesh exceeded {MAX_VIZ_ABSORBERS} absorbers"
            ));
        }
        let col = self.avail_write[t].max(self.avail_read[t]);
        self.ensure_col(col)?.absorbers.push(OpticalAbsorber {
            column: col,
            bit: t,
        });
        self.avail_write[t] = col + 1;
        self.oeo_absorptions += 1;
        Ok(())
    }
}

pub(super) fn schedule_gates(prog: GateProgram, name: &str) -> Result<OpticalMeshSpec, String> {
    let mut sched = Scheduler::new(prog.total_bits);
    for gate in prog.gates {
        match gate {
            GateOp::Not(t) => sched.push_single(t, None, PI, 0.0, OpticalMziKind::Not)?,
            GateOp::Cnot(c, t) => sched.push_single(t, Some(c), PI, 0.0, OpticalMziKind::Cnot)?,
            GateOp::Toffoli(c1, c2, t) => {
                sched.push_single(t, Some(c2), FRAC_PI_2, 0.0, OpticalMziKind::ToffoliV)?;
                sched.push_single(c2, Some(c1), PI, 0.0, OpticalMziKind::ToffoliCnot)?;
                sched.push_single(t, Some(c2), -FRAC_PI_2, 0.0, OpticalMziKind::ToffoliVdag)?;
                sched.push_single(c2, Some(c1), PI, 0.0, OpticalMziKind::ToffoliCnot)?;
                sched.push_single(t, Some(c1), FRAC_PI_2, 0.0, OpticalMziKind::ToffoliV)?;
            }
            GateOp::Swap(a, b) => sched.push_swap(a, b)?,
            GateOp::Absorb(t) => sched.push_absorb(t)?,
        }
    }

    let store_bits = prog.vars.len() * prog.width;
    let mut waveguides = Vec::with_capacity(2 * prog.total_bits);
    let mut data_waveguides = 0usize;
    let mut ancilla_waveguides = 0usize;
    for bit in 0..prog.total_bits {
        let (role, base_label) = if bit < store_bits {
            let var_idx = bit / prog.width;
            let bit_in_var = bit % prog.width;
            let is_anc = prog.zero_vars.contains(&var_idx);
            let role = if is_anc {
                WaveguideRole::Ancilla
            } else {
                WaveguideRole::Data
            };
            (role, format!("{}[{bit_in_var}]", prog.vars[var_idx]))
        } else {
            (WaveguideRole::Ancilla, format!("anc[{}]", bit - store_bits))
        };
        for pol in 0..2u8 {
            match role {
                WaveguideRole::Data => data_waveguides += 1,
                WaveguideRole::Ancilla => ancilla_waveguides += 1,
            }
            waveguides.push(WaveguideTrack {
                rail: 2 * bit + usize::from(pol),
                bit,
                rail_in_bit: pol,
                role,
                label: format!("{base_label} |{pol}>"),
            });
        }
    }

    let optical_depth = sched.columns.iter().filter(|c| !c.mzis.is_empty()).count();
    let crossing_count = sched.bit_crossings.into_iter().max().unwrap_or(0);
    let waveguide_propagation_db = (optical_depth as f64) * MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM;
    let insertion_loss_db = (optical_depth as f64) * MZI_LOSS_DB
        + (crossing_count as f64) * CROSSING_LOSS_DB
        + waveguide_propagation_db;
    let spec = OpticalMeshSpec {
        name: name.to_string(),
        width: prog.width,
        waveguides,
        columns: sched.columns,
        summary: OpticalMeshSummary {
            waveguide_count: 2 * prog.total_bits,
            data_waveguides,
            ancilla_waveguides,
            mzi_count: sched.mzi_count,
            phase_shifter_count: 2 * sched.mzi_count,
            optical_depth,
            crossing_count,
            waveguide_propagation_db,
            insertion_loss_db,
            garbage_bits: sched.oeo_absorptions,
            oeo_absorptions: sched.oeo_absorptions,
        },
    };
    spec.validate()?;
    Ok(spec)
}

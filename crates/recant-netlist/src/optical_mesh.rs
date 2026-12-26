#![doc = "ASAP Clements rectangular MZI mesh scheduler, silicon-photonics loss calculation, and mesh rendering."]

use std::f64::consts::{FRAC_PI_2, PI};
use std::fmt::Write;

use crate::optical::{
    CROSSING_LOSS_DB, ClementsColumn, ClementsMesh, MAX_OPTICAL_MZIS, MZI_LOSS_DB, MZI_PITCH_CM,
    MziCell, MziKind, OeoAbsorber, OpticalMetrics, RevCircuit, RevGate, WAVEGUIDE_LOSS_DB_PER_CM,
};

struct MeshScheduler {
    total_bits: usize,
    avail_after_write: Vec<usize>,
    avail_after_read: Vec<usize>,
    bit_crossings: Vec<usize>,
    columns: Vec<ClementsColumn>,
    mzi_count: usize,
}

impl MeshScheduler {
    fn new(total_bits: usize) -> Self {
        Self {
            total_bits,
            avail_after_write: vec![0; total_bits],
            avail_after_read: vec![0; total_bits],
            bit_crossings: vec![0; total_bits],
            columns: Vec::new(),
            mzi_count: 0,
        }
    }

    fn ensure_col(&mut self, col: usize) -> &mut ClementsColumn {
        while self.columns.len() <= col {
            let idx = self.columns.len();
            self.columns.push(ClementsColumn {
                index: idx,
                mzis: Vec::new(),
                absorbers: Vec::new(),
                crossings: 0,
            });
        }
        &mut self.columns[col]
    }

    fn check_bit(&self, bit: usize) -> Result<(), String> {
        if bit >= self.total_bits {
            return Err(format!(
                "optical bit index {bit} out of range (0..{})",
                self.total_bits
            ));
        }
        Ok(())
    }

    fn schedule_single(
        &mut self,
        target: usize,
        control: Option<usize>,
        theta: f64,
        phi: f64,
        kind: MziKind,
    ) -> Result<(), String> {
        self.check_bit(target)?;
        let mut col = self.avail_after_write[target].max(self.avail_after_read[target]);
        if let Some(c) = control {
            self.check_bit(c)?;
            if c == target {
                return Err(format!("control bit {c} aliases target bit {target}"));
            }
            col = col.max(self.avail_after_write[c]);
        }
        self.mzi_count += 1;
        if self.mzi_count > MAX_OPTICAL_MZIS {
            return Err(format!(
                "optical mesh exceeded {MAX_OPTICAL_MZIS} MZI cells"
            ));
        }
        self.ensure_col(col).mzis.push(MziCell {
            column: col,
            rail_a: 2 * target,
            rail_b: 2 * target + 1,
            control,
            theta,
            phi,
            kind,
        });
        self.avail_after_write[target] = col + 1;
        if let Some(c) = control {
            self.avail_after_read[c] = self.avail_after_read[c].max(col + 1);
        }
        Ok(())
    }

    fn schedule_swap_pair(
        &mut self,
        a: usize,
        b: usize,
        control: Option<usize>,
        kind: MziKind,
    ) -> Result<(), String> {
        self.check_bit(a)?;
        self.check_bit(b)?;
        if a == b {
            return Err(format!("swap target bit {a} aliases itself"));
        }
        let mut col = self.avail_after_write[a]
            .max(self.avail_after_read[a])
            .max(self.avail_after_write[b])
            .max(self.avail_after_read[b]);
        if let Some(c) = control {
            self.check_bit(c)?;
            if c == a || c == b {
                return Err(format!("control bit {c} aliases swap bits ({a}, {b})"));
            }
            col = col.max(self.avail_after_write[c]);
        }
        self.mzi_count += 2;
        if self.mzi_count > MAX_OPTICAL_MZIS {
            return Err(format!(
                "optical mesh exceeded {MAX_OPTICAL_MZIS} MZI cells"
            ));
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let dist = hi - lo;
        let path_crossings = 4 * dist - 2;
        let cslot = self.ensure_col(col);
        cslot.mzis.push(MziCell {
            column: col,
            rail_a: 2 * lo,
            rail_b: 2 * hi,
            control,
            theta: PI,
            phi: 0.0,
            kind,
        });
        cslot.mzis.push(MziCell {
            column: col,
            rail_a: 2 * lo + 1,
            rail_b: 2 * hi + 1,
            control,
            theta: PI,
            phi: 0.0,
            kind,
        });
        cslot.crossings = cslot.crossings.max(path_crossings);
        self.bit_crossings[a] += path_crossings;
        self.bit_crossings[b] += path_crossings;
        self.avail_after_write[a] = col + 1;
        self.avail_after_write[b] = col + 1;
        if let Some(c) = control {
            self.avail_after_read[c] = self.avail_after_read[c].max(col + 1);
        }
        Ok(())
    }

    fn schedule_absorb(&mut self, target: usize) -> Result<(), String> {
        self.check_bit(target)?;
        let col = self.avail_after_write[target].max(self.avail_after_read[target]);
        self.ensure_col(col).absorbers.push(OeoAbsorber {
            column: col,
            bit: target,
        });
        self.avail_after_write[target] = col + 1;
        Ok(())
    }
}

impl ClementsMesh {
    #[doc = "Lower a reversible bit-level circuit into an ASAP-scheduled Clements rectangular MZI mesh."]
    pub fn from_circuit(circuit: &RevCircuit) -> Result<Self, String> {
        let mut sched = MeshScheduler::new(circuit.total_bits);
        for &gate in &circuit.gates {
            match gate {
                RevGate::Not { target } => {
                    sched.schedule_single(target, None, PI, 0.0, MziKind::Not)?;
                }
                RevGate::Swap { a, b } => {
                    sched.schedule_swap_pair(a, b, None, MziKind::Swap)?;
                }
                RevGate::Cnot { control, target } => {
                    sched.schedule_single(target, Some(control), PI, 0.0, MziKind::Cnot)?;
                }
                RevGate::Toffoli {
                    control1,
                    control2,
                    target,
                } => {
                    if control1 == control2 || control1 == target || control2 == target {
                        return Err(format!(
                            "toffoli bits ({control1}, {control2}, {target}) must be distinct"
                        ));
                    }
                    sched.schedule_single(
                        target,
                        Some(control2),
                        FRAC_PI_2,
                        0.0,
                        MziKind::ToffoliV,
                    )?;
                    sched.schedule_single(
                        control2,
                        Some(control1),
                        PI,
                        0.0,
                        MziKind::ToffoliCnot,
                    )?;
                    sched.schedule_single(
                        target,
                        Some(control2),
                        -FRAC_PI_2,
                        0.0,
                        MziKind::ToffoliVdag,
                    )?;
                    sched.schedule_single(
                        control2,
                        Some(control1),
                        PI,
                        0.0,
                        MziKind::ToffoliCnot,
                    )?;
                    sched.schedule_single(
                        target,
                        Some(control1),
                        FRAC_PI_2,
                        0.0,
                        MziKind::ToffoliV,
                    )?;
                }
                RevGate::Fredkin { control, a, b } => {
                    sched.schedule_swap_pair(a, b, Some(control), MziKind::Fredkin)?;
                }
                RevGate::OeoAbsorb { target } => {
                    sched.schedule_absorb(target)?;
                }
            }
        }
        let optical_depth = sched
            .columns
            .iter()
            .filter(|col| !col.mzis.is_empty())
            .count();
        let crossing_count = sched.bit_crossings.into_iter().max().unwrap_or(0);
        let waveguide_propagation_db =
            (optical_depth as f64) * MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM;
        let insertion_loss_db = (optical_depth as f64) * MZI_LOSS_DB
            + (crossing_count as f64) * CROSSING_LOSS_DB
            + waveguide_propagation_db;
        let oeo_absorptions = circuit.gate_counts.oeo_absorb;
        let metrics = OpticalMetrics {
            waveguide_count: 2 * circuit.total_bits,
            data_waveguides: 2 * circuit.data_bits,
            ancilla_waveguides: 2 * circuit.ancilla_bits,
            mzi_count: sched.mzi_count,
            phase_shifter_count: 2 * sched.mzi_count,
            optical_depth,
            crossing_count,
            waveguide_propagation_db,
            insertion_loss_db,
            garbage_bits: oeo_absorptions,
            oeo_absorptions,
            gate_counts: circuit.gate_counts,
        };
        Ok(Self {
            vars: circuit.vars.clone(),
            width: circuit.width,
            zero_vars: circuit.zero_vars.clone(),
            store_bits: circuit.store_bits(),
            total_bits: circuit.total_bits,
            columns: sched.columns,
            metrics,
        })
    }

    #[doc = "Concise readable single-line summary for module `top`."]
    pub fn render_summary(&self, top: &str) -> String {
        let m = &self.metrics;
        let g = &m.gate_counts;
        format!(
            "module {top} [optical]: width={} waveguides={} (data={} ancilla={}) mzis={} phase_shifters={} optical_depth={} crossings={} loss={:.3}dB (mzi={:.3} cross={:.3} prop={:.3}) gates=(not={} swap={} cnot={} toffoli={} fredkin={}) garbage={} oeo_absorptions={}",
            self.width,
            m.waveguide_count,
            m.data_waveguides,
            m.ancilla_waveguides,
            m.mzi_count,
            m.phase_shifter_count,
            m.optical_depth,
            m.crossing_count,
            m.insertion_loss_db,
            (m.optical_depth as f64) * MZI_LOSS_DB,
            (m.crossing_count as f64) * CROSSING_LOSS_DB,
            m.waveguide_propagation_db,
            g.not,
            g.swap,
            g.cnot,
            g.toffoli,
            g.fredkin,
            m.garbage_bits,
            m.oeo_absorptions,
        )
    }

    #[doc = "Render a deterministic textual Clements MZI mesh netlist for `-o` export."]
    pub fn render_mesh(&self, top: &str) -> String {
        let m = &self.metrics;
        let mut out = String::with_capacity(256 + m.mzi_count.saturating_mul(64));
        let _ = writeln!(out, "clements_mesh {top}");
        let _ = writeln!(
            out,
            "width {} waveguides {} data_waveguides {} ancilla_waveguides {} mzis {} phase_shifters {} optical_depth {} crossings {} insertion_loss_db {:.6} garbage_bits {} oeo_absorptions {}",
            self.width,
            m.waveguide_count,
            m.data_waveguides,
            m.ancilla_waveguides,
            m.mzi_count,
            m.phase_shifter_count,
            m.optical_depth,
            m.crossing_count,
            m.insertion_loss_db,
            m.garbage_bits,
            m.oeo_absorptions,
        );
        for col in &self.columns {
            let _ = writeln!(
                out,
                "column {} mzis={} absorbers={} crossings={}",
                col.index,
                col.mzis.len(),
                col.absorbers.len(),
                col.crossings,
            );
            for mzi in &col.mzis {
                match mzi.control {
                    Some(c) => {
                        let _ = writeln!(
                            out,
                            "  mzi {} rails=({},{}) ctrl={} theta={:.9} phi={:.9}",
                            mzi.kind.as_str(),
                            mzi.rail_a,
                            mzi.rail_b,
                            c,
                            mzi.theta,
                            mzi.phi,
                        );
                    }
                    None => {
                        let _ = writeln!(
                            out,
                            "  mzi {} rails=({},{}) ctrl=none theta={:.9} phi={:.9}",
                            mzi.kind.as_str(),
                            mzi.rail_a,
                            mzi.rail_b,
                            mzi.theta,
                            mzi.phi,
                        );
                    }
                }
            }
            for abs in &col.absorbers {
                let _ = writeln!(
                    out,
                    "  oeo_absorb bit={} rails=({},{})",
                    abs.bit,
                    2 * abs.bit,
                    2 * abs.bit + 1,
                );
            }
        }
        out
    }
}

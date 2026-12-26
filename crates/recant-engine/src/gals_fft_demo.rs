use recant_mir::wf::Checked;

use crate::config::{Config, Segment, Topology};
use crate::gals_exec::{Connection, Dir, GalsError, GalsExecutor, IslandClock, RunStats};
use crate::gals_wdm::InterconnectSpec;
use crate::kernels::Plan;
use crate::map::map_on;
use crate::op::Op;

/// Conditions of one run of the same mapped slot streams.
#[derive(Clone, Debug, PartialEq)]
pub struct FftMode {
    /// Display name supplied by the caller.
    pub name: String,
    /// Clocks for the two halves of the four-PE row.
    pub clocks: [IslandClock; 2],
    /// The two directed links use the same physical assumptions.
    pub link: InterconnectSpec,
}

/// Costs of a run that matched all reference words and reversed cleanly.
#[derive(Clone, Debug, PartialEq)]
pub struct FftComparison {
    /// Placement and clocks.
    pub mode: FftMode,
    /// Forward costs only.
    pub forward: RunStats,
}

/// Portability results. Construction checks both directions before
/// returning any rows. The same output records apply to every row.
#[derive(Clone, Debug, PartialEq)]
pub struct FftReport {
    /// Input, intermediate stages and transform, 64 words per record.
    pub outputs: Vec<Vec<u32>>,
    /// Verified configurations in caller order.
    pub rows: Vec<FftComparison>,
}

/// The automatic mapper homes the 71 words of fft8_q15 on four sites
/// along the north edge. The cut between sites 1 and 2 carries real
/// butterfly operands and results in both directions. No operation is
/// rescheduled, including the padding for local pipeline hazards.
pub struct Fft8Demo {
    plans: [Plan; 2],
    outputs: Vec<Vec<u32>>,
    north: [Vec<u32>; 4],
}

fn half(plan: &Plan, first: usize) -> Plan {
    let original = &plan.config;
    let mut config = Config::new(Topology { rows: 1, cols: 2 });
    config.repeat = original.repeat;
    let local = |pe: usize| pe.checked_sub(first).filter(|&p| p < 2);
    for &(pe, reg, word) in &original.consts {
        if let Some(p) = local(pe) {
            config.consts.push((p, reg, word));
        }
    }
    for segment in &original.segments {
        config.segments.push(Segment {
            repeat: segment.repeat,
            slots: segment
                .slots
                .iter()
                .map(|slot| slot[first..first + 2].to_vec())
                .collect(),
        });
    }
    let inputs = plan
        .inputs
        .iter()
        .filter_map(|(port, words)| local(*port).map(|p| (p, words.clone())))
        .collect();
    Plan { config, inputs }
}

impl Fft8Demo {
    /// Compile the checked scoped fft8_q15 module with one lane of input
    /// records. Parsing stays with the caller. Verify the uncut engine
    /// against the interpreter on the complete store, then invert it.
    pub fn compile(program: &Checked<'_>, inputs: &[[u32; 16]]) -> Result<Self, String> {
        if program.module().vars.len() != 71 || inputs.is_empty() {
            return Err("expected fft8_q15 with at least one input".into());
        }
        let records = inputs.iter().map(|x| x.to_vec()).collect();
        let mapped = map_on(program, &(0..16).collect::<Vec<_>>(), &[records], 4)
            .map_err(|e| e.to_string())?;
        let cfg = &mapped.plan.config;
        if mapped.sent != (0..64).collect::<Vec<_>>()
            || cfg.topo != Topology::DEFAULT
            || !cfg.live.is_empty()
            || !cfg.tokens.is_empty()
            || cfg.consts.iter().any(|&(pe, _, _)| pe >= 4)
            || mapped.plan.inputs.iter().any(|(p, _)| *p >= 4)
            || cfg
                .segments
                .iter()
                .flat_map(|s| &s.slots)
                .any(|slot| slot[4..].iter().any(|&op| op != Op::Nop))
        {
            return Err("expected a single north-edge FFT lane".into());
        }

        let mut reference = mapped
            .plan
            .execute()
            .map_err(|e| format!("lockstep {e:?}"))?;
        let [outputs]: [Vec<Vec<u32>>; 1] = mapped
            .outputs(&reference)
            .try_into()
            .map_err(|_| "unexpected lane count")?;
        if outputs.len() != inputs.len() {
            return Err("missing lockstep records".into());
        }
        for (input, output) in inputs.iter().zip(&outputs) {
            let mut start = [0; 71];
            start[..16].copy_from_slice(input);
            let end = recant_mir::interp::run(program, Dir::Forward, 64, 4096, &start)
                .map_err(|e| format!("interpreter {e:?}"))?;
            if end[..64] != output[..] || end[64..] != [0; 7] {
                return Err("lockstep and interpreter stores differ".into());
            }
        }
        let north = std::array::from_fn(|port| reference.engine.output(port).to_vec());
        reference
            .engine
            .run(cfg.cycles(), true)
            .map_err(|e| format!("inverse {e:?}"))?;
        if reference.engine.state() != &reference.initial {
            return Err("lockstep inversion failed".into());
        }
        Ok(Self {
            plans: [half(&mapped.plan, 0), half(&mapped.plan, 2)],
            outputs,
            north,
        })
    }

    /// Build a fresh split run for prefix, pause and reversal checks.
    pub fn executor(&self, mode: &FftMode) -> Result<GalsExecutor, GalsError> {
        let topo = self.plans[0].config.topo;
        let east = (0, topo.port(1, crate::op::Dir::E).expect("east edge"));
        let west = (1, topo.port(0, crate::op::Dir::W).expect("west edge"));
        let links = [(east, west), (west, east)].map(|(from, to)| Connection {
            from,
            to,
            spec: mode.link,
        });
        GalsExecutor::new(
            mode.clocks
                .into_iter()
                .zip(self.plans.iter().cloned())
                .collect(),
            &links,
        )
    }

    /// Require every north port to match the lockstep stream word for
    /// word, including all intermediate stages. Check for stranded tokens
    /// and garbage, then invert with the same budget per direction.
    pub fn compare(&self, modes: &[FftMode], max_ticks: u64) -> Result<FftReport, GalsError> {
        if modes.is_empty() {
            return Err(GalsError::Invalid("empty FFT comparison"));
        }
        let mut rows = Vec::new();
        for mode in modes {
            let mut executor = self.executor(mode)?;
            let initial = executor.state();
            executor.run(Dir::Forward, max_ticks)?;
            let end = executor.state();
            let forward = executor.stats();
            if end.channels.iter().any(|c| !c.is_empty())
                || forward.links.iter().any(|l| l.words == 0)
                || end.islands.iter().enumerate().any(|(i, s)| {
                    s.outputs[..2] != self.north[2 * i..2 * i + 2]
                        || s.outputs[2..].iter().any(|p| !p.is_empty())
                        || s.inputs.iter().any(|p| !p.is_empty())
                        || s.regs != initial.islands[i].regs
                        || s.latches != initial.islands[i].latches
                })
            {
                return Err(GalsError::Invalid("FFT forward mismatch"));
            }
            executor.run(Dir::Backward, max_ticks)?;
            if executor.state() != initial {
                return Err(GalsError::Invalid("FFT inversion failed"));
            }
            rows.push(FftComparison {
                mode: mode.clone(),
                forward,
            });
        }
        Ok(FftReport {
            outputs: self.outputs.clone(),
            rows,
        })
    }
}

use super::Anchor;
use recant_spice::tank_schema::{ADDER_SE, MUL_HIGH_SE};
use recant_workloads::fft::Cq15;
use recant_workloads::qgemm::Lcg;
use recant_workloads::rev_transformer::{Config, RevTransformer};
use recant_workloads::spatial_pipelines::{self as spatial, Policy, Run, Schedule, Stats};
use recant_workloads::{chacha20, fft, fir, wavelet};

const SCHEDULE: Schedule = Schedule {
    policy: Policy::RoundRobin,
    capacity: 2,
};

/// Successful Kahn steps and their serial 32-bit datapath projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Island {
    /// Stage in forward pipeline order.
    pub name: &'static str,
    /// Local frame invocations plus sends and receives.
    pub steps: usize,
    /// Lossy local frame invocations. All other steps are reversible.
    pub commits: usize,
    /// Projected arithmetic, permutation and endpoint instructions.
    pub instructions: usize,
    /// Issued 2LAL stage equivalents.
    pub stages: u64,
}

/// Directed FIFO from island i to i+1. A scorecard row assigns its medium.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Delivered words, each counted only once.
    pub words: usize,
    /// Physical bits in one pipeline word.
    pub word_bits: usize,
    /// Allocated FIFO slots.
    pub capacity: usize,
    /// Maximum occupied slots observed by the scheduler.
    pub peak: usize,
}

/// One checked forward batch. The two makespans include FIFO backpressure.
#[derive(Clone, Debug, PartialEq)]
pub struct Workload {
    /// Pipeline name.
    pub name: String,
    /// Per-island events.
    pub islands: Vec<Island>,
    /// Internal transfers in forward order.
    pub channels: Vec<Channel>,
    /// Elapsed adiabatic cycles [I].
    pub makespan_cycles: usize,
    /// Elapsed unit-CPI issue slots before applying the CMOS anchor [I].
    pub issue_slots: usize,
    /// Gate-level price source.
    pub anchor: Anchor,
}

impl Workload {
    /// Reject inconsistent or empty traces before pricing.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.islands.len() < 2
            || self.channels.len() != self.islands.len() - 1
            || self.makespan_cycles == 0
            || self.issue_slots == 0
        {
            return Err("invalid pipeline shape or makespan".into());
        }
        for c in &self.channels {
            if c.words == 0
                || !(1..=64).contains(&c.word_bits)
                || c.peak == 0
                || c.peak > c.capacity.min(c.words)
            {
                return Err("invalid FIFO traffic, width or capacity".into());
            }
        }
        let mut steps = 0usize;
        for (i, island) in self.islands.iter().enumerate() {
            steps = steps
                .checked_add(island.steps)
                .ok_or("island step overflow")?;
            let local = island
                .steps
                .checked_sub(i.checked_sub(1).map_or(0, |j| self.channels[j].words))
                .and_then(|n| n.checked_sub(self.channels.get(i).map_or(0, |c| c.words)));
            if local.is_none_or(|n| n == 0 || n < island.commits)
                || island.instructions < island.steps
                || island.instructions > self.issue_slots
                || self.issue_slots > self.makespan_cycles
                || island.stages == 0
            {
                return Err("invalid island operations".into());
            }
        }
        self.anchor.validate()
    }

    /// Total payload bits including repeated passes.
    pub fn payload_bits(&self) -> f64 {
        self.channels
            .iter()
            .map(|c| c.words as f64 * c.word_bits as f64)
            .sum()
    }
}

#[derive(Clone, Copy)]
struct Frame {
    name: &'static str,
    adds: usize,
    products: usize,
    moves: usize,
    lossy: bool,
}

fn frame(name: &'static str, adds: usize, products: usize, moves: usize, lossy: bool) -> Frame {
    Frame {
        name,
        adds,
        products,
        moves,
        lossy,
    }
}

impl Frame {
    fn cycles(self, adiabatic: bool) -> usize {
        let mul = if adiabatic {
            crate::crossover::PRODUCT_CYCLES
        } else {
            1
        };
        self.adds + self.products * mul + self.moves
    }

    fn island(self, frames: usize, endpoints: usize, lanes: usize) -> Island {
        let moves = self.moves * frames + endpoints * lanes;
        Island {
            name: self.name,
            steps: frames + endpoints,
            commits: usize::from(self.lossy) * frames,
            instructions: self.cycles(false) * frames + endpoints * lanes,
            stages: (self.adds as u64 * ADDER_SE + self.products as u64 * MUL_HIGH_SE)
                * frames as u64
                + 32 * moves as u64,
        }
    }
}

#[doc = "A slot is reusable after its receive completes. Each endpoint issues one
32-bit move per cycle. Each pass has a barrier. Frames in a pass can overlap."]
fn makespan(
    program: &[Frame],
    widths: &[usize],
    lanes: usize,
    frames: usize,
    adiabatic: bool,
) -> usize {
    let mut time = vec![0; program.len()];
    let mut free = vec![[0; SCHEDULE.capacity]; widths.len()];
    for f in 0..frames {
        for (i, stage) in program.iter().enumerate() {
            time[i] += stage.cycles(adiabatic);
            if let Some(&width) = widths.get(i) {
                for word in 0..width {
                    let slot = &mut free[i][(f * width + word) % SCHEDULE.capacity];
                    time[i] = time[i].max(*slot) + lanes;
                    time[i + 1] = time[i + 1].max(time[i]) + lanes;
                    *slot = time[i + 1];
                }
            }
        }
    }
    time[program.len() - 1]
}

fn checked<T: Eq>(
    run: Result<Run<T>, spatial::SpatialPipelineError>,
    golden: T,
) -> Result<Stats, String> {
    let run = run.map_err(|e| format!("spatial execution failed: {e:?}"))?;
    if run.output != golden {
        return Err("spatial output differs from sequential golden".into());
    }
    Ok(run.stats)
}

fn trace<Word>(
    name: &str,
    kernel: &'static str,
    stats: Stats,
    passes: usize,
    program: &[Frame],
) -> Result<Workload, String> {
    let word_bits = size_of::<Word>() * 8;
    let lanes = word_bits.div_ceil(32);
    let transfers: usize = stats.channels.iter().map(|c| c.transfers).sum();
    let invocations = stats
        .island_steps
        .checked_sub(2 * transfers)
        .ok_or("more transfers than steps")?;
    if stats.channels.len() + 1 != program.len()
        || invocations == 0
        || !invocations.is_multiple_of(program.len() * passes)
    {
        return Err(format!("unexpected {name} schedule"));
    }
    let frames = invocations / program.len();
    let mut endpoints = vec![0; program.len()];
    let mut widths = Vec::new();
    let mut channels = Vec::new();
    for (i, c) in stats.channels.iter().enumerate() {
        if c.occupancy != 0 || !c.transfers.is_multiple_of(frames) {
            return Err(format!("incomplete {name} FIFO"));
        }
        endpoints[i] += c.transfers;
        endpoints[i + 1] += c.transfers;
        widths.push(c.transfers / frames);
        channels.push(Channel {
            words: c.transfers,
            word_bits,
            capacity: SCHEDULE.capacity,
            peak: c.peak_occupancy,
        });
    }
    let cycles = |adiabatic| passes * makespan(program, &widths, lanes, frames / passes, adiabatic);
    let batch = Workload {
        name: name.into(),
        islands: program
            .iter()
            .zip(endpoints)
            .map(|(p, n)| p.island(frames, n, lanes))
            .collect(),
        channels,
        makespan_cycles: cycles(true),
        issue_slots: cycles(false),
        anchor: Anchor::load(kernel)?,
    };
    batch.validate()?;
    Ok(batch)
}

/// Run the five inputs of spatial_pipelines::verify at depth two and check
/// each sequential result. Count arithmetic in the forward frame only.
/// FFT counts four products and six additions per butterfly. The transformer
/// counts projection and attention MACs, coupling adds and boundary moves.
/// Normalization, rounding logic, softmax and control are excluded.
pub fn workloads() -> Result<Vec<Workload>, String> {
    let mut rng = Lcg(2589);
    let signal = std::array::from_fn(|_| Cq15 {
        re: rng.next_i16(),
        im: rng.next_i16(),
    });
    let butterflies = signal.len() / 2;
    let stage = |name| frame(name, 6 * butterflies, 4 * butterflies, 0, true);
    let fft = trace::<Cq15>(
        "fft8_q15",
        "fft",
        checked(spatial::fft8_q15(&signal, SCHEDULE), fft::fft_q15(&signal))?,
        1,
        &[
            frame("Ingress", 0, 0, signal.len(), false),
            stage("Stage0"),
            stage("Stage1"),
            stage("Stage2/Egress"),
        ],
    )?;

    let taps = [32767, -16384, 8192, 12345, -32768];
    let samples: Vec<_> = (0..16).map(|_| rng.next_i16()).collect();
    let fir = trace::<i64>(
        "fir_q15",
        "fir",
        checked(
            spatial::fir_q15(&taps, &samples, SCHEDULE),
            fir::filter(&taps, &samples),
        )?,
        1,
        &[
            frame("Input/Delay", 0, 0, taps.len(), true),
            frame("TapBankA + TapBankB", taps.len() - 2, taps.len(), 0, true),
            frame("Accum/Egress", 1, 0, 0, true),
        ],
    )?;

    let key = std::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let initial = chacha20::initial_state(&key, 1, &nonce);
    let mut permuted = initial;
    chacha20::rounds(&mut permuted);
    let arx = trace::<u32>(
        "chacha20_arx",
        "chacha20",
        checked(spatial::chacha20_arx(initial, SCHEDULE), permuted)?,
        10,
        &["ColumnQR_01", "ColumnQR_23", "DiagQR_01", "DiagQR_23"]
            .map(|name| frame(name, 2 * 4, 0, 2 * 8, false)),
    )?;

    let wave = [
        0,
        0,
        -7,
        4,
        8,
        -3,
        -1,
        1,
        wavelet::MAX_INT_INPUT,
        -wavelet::MAX_INT_INPUT,
    ];
    let haar = trace::<i32>(
        "haar_lift",
        "wavelet_haar",
        checked(
            spatial::haar_lift(&wave, SCHEDULE),
            wavelet::haar_forward_int(&wave),
        )?,
        1,
        &[
            frame("Split", 0, 0, 1, false),
            frame("Predict", 1, 0, 0, false),
            frame("Update", 1, 0, 1, false),
        ],
    )?;

    let c = Config {
        seq_len: 3,
        d_model: 4,
        num_heads: 2,
        ffn_dim: 7,
        num_layers: 3,
    };
    let net = RevTransformer::seeded(c, 42).map_err(|e| format!("{e:?}"))?;
    let n = c.d_model * c.seq_len;
    let tokens: Vec<_> = (0..2 * n).map(|_| rng.next_i8()).collect();
    let mut projected = tokens.clone();
    net.forward(&mut projected).map_err(|e| format!("{e:?}"))?;
    let coupling = |name, macs| frame(name, macs + n, macs, 0, false);
    let transformer = trace::<i8>(
        "rev_transformer",
        "qgemm",
        checked(spatial::rev_transformer(&net, &tokens, SCHEDULE), projected)?,
        c.num_layers,
        &[
            frame("Embed/Split", 0, 0, tokens.len(), false),
            coupling("AttnCoupling", n * (4 * c.d_model + 2 * c.seq_len)),
            coupling("FfnCoupling", n * 2 * c.ffn_dim),
            frame("Output", 0, 0, tokens.len(), false),
        ],
    )?;

    Ok(vec![fft, fir, arx, haar, transformer])
}

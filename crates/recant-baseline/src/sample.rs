//! Sampled gate-level activity for the workloads too long for a full
//! timed gate-level run (#272): the window schedule, the checkpoint
//! resume stub, the testbench's window lines, and the estimate.
//!
//! Method. A workload of `T` RTL cycles is cut into [`WINDOWS`] equal
//! strata. The RTL run (`rtl` step) takes one checkpoint per stratum: at
//! the first jump or taken-branch target fetched after cycle
//! [`triggers`]`[k]` (the stratum's centre less half of warm-up and
//! window) it writes the memory, the registers and the PC; PicoRV32
//! prefetches during other instructions, but resolves a jump before its
//! next fetch, as after the stub's `jal`, and drops a taken branch's
//! prefetch before the target's fetch. Each
//! checkpoint is resumed on the post-route netlist with SDF delays: the
//! testbench serves a stub ([`stub`]) that loads the registers from the
//! state port [`STATE`] and jumps to the PC; from that fetch on the core
//! runs the workload. The first [`WARMUP_CYCLES`] cycles flush the core's
//! non-architectural state (operand and decode registers, the memory
//! interface); the next [`WINDOW_CYCLES`] are dumped to the VCD that
//! OpenSTA and the toggle count read. The window's energy per cycle and
//! toggles per cycle stand for its whole stratum ([`estimate`]).
//!
//! Check. Over warm-up and window, both the RTL run and the resumed
//! gate-level run hash every bus transaction (cycle from the window's
//! start, address, instruction flag, write strobes and written data); the
//! two [`HashLine`]s must be equal, so the gate-level window follows the
//! RTL run cycle for cycle, and the RTL run's results equal the golden
//! values.

use crate::energy::Run;
use crate::reports::{Power, PowerRow};
use crate::vcd::Toggles;
use crate::{design, mix};

/// Windows per sampled workload: one per stratum.
pub const WINDOWS: u64 = 12;
/// Cycles of each measured window.
pub const WINDOW_CYCLES: u64 = 5_000;
/// Cycles run before each window, not measured.
pub const WARMUP_CYCLES: u64 = 1_000;
/// Cycles a stratum needs beyond warm-up and window: the checkpoint waits
/// for the next jump or taken-branch target after its trigger.
const STRATUM_SLACK: u64 = 2_000;

/// The testbench's register-state port (resume runs only): a load from
/// `STATE + 4 i` returns register `x_i` of the checkpoint. 4 KiB aligned,
/// so the stub's `lui` alone sets the base.
pub const STATE: u32 = 0x1000_1000;
/// The words of the stub: `lui`, 31 loads, `jal`.
pub const STUB_WORDS: usize = 33;
/// The cycle limit of a resumed window: the stub (about 230 cycles in the
/// slice 4 runs), warm-up and window, with room to spare; a resume that
/// never reaches the checkpoint's PC fails here.
pub const RESUME_MAX_CYCLES: u64 = 2 * (WARMUP_CYCLES + WINDOW_CYCLES);

/// The windows of a workload of `cycles` RTL cycles: [`WINDOWS`], or fewer
/// when a stratum would be shorter than warm-up, window and slack.
pub fn windows(cycles: u64) -> u64 {
    WINDOWS.min(cycles / (WARMUP_CYCLES + WINDOW_CYCLES + STRATUM_SLACK))
}

/// The cycle after which checkpoint `k` is taken, for a workload of
/// `cycles` RTL cycles: the centre of stratum `k` less half of warm-up and
/// window.
pub fn triggers(cycles: u64) -> Vec<u64> {
    let n = windows(cycles);
    let half = (WARMUP_CYCLES + WINDOW_CYCLES) / 2;
    (0..n)
        .map(|k| ((2 * k + 1) * cycles / (2 * n)).saturating_sub(half))
        .collect()
}

/// The length in cycles of each of `n` strata of a `cycles`-cycle run.
pub fn strata(cycles: u64, n: u64) -> Vec<u64> {
    (0..n)
        .map(|k| (k + 1) * cycles / n - k * cycles / n)
        .collect()
}

fn i_type(imm: i32, rs1: u32, funct3: u32, rd: u32, opcode: u32) -> u32 {
    ((imm as u32 & 0xfff) << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | opcode
}

fn jal(rd: u32, offset: i32) -> u32 {
    let o = offset as u32;
    (((o >> 20) & 1) << 31)
        | (((o >> 1) & 0x3ff) << 21)
        | (((o >> 11) & 1) << 20)
        | (((o >> 12) & 0xff) << 12)
        | (rd << 7)
        | 0b110_1111
}

/// The resume stub, served from the reset address 0: `lui x31, STATE`,
/// `lw x_i, 4i(x31)` for i = 1..31 (x31 last, its own base), then
/// `jal x0` to `pc`.
pub fn stub(pc: u32) -> Vec<u32> {
    let mut out = vec![STATE | (31 << 7) | 0b011_0111];
    for i in 1..32 {
        out.push(i_type(4 * i as i32, 31, 0b010, i, 0b000_0011));
    }
    out.push(jal(0, pc as i32 - 4 * 32));
    out
}

/// The testbench's `HASH` line: the transactions of one checkpoint's
/// warm-up and window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashLine {
    /// The checkpoint.
    pub k: u64,
    /// The cycle the window's first fetch was served (RTL run: from reset
    /// release; resume run: from its own reset release).
    pub start: u64,
    /// Cycles hashed.
    pub cycles: u64,
    /// Instruction fetches in them.
    pub fetches: u64,
    /// The hash.
    pub hash: u64,
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}

impl HashLine {
    /// The `HASH` lines of a log, in order; an `ERROR` line is an error.
    pub fn parse_all(log: &str) -> Result<Vec<Self>, String> {
        if let Some(e) = log.lines().find(|l| l.starts_with("ERROR")) {
            return Err(e.to_string());
        }
        log.lines()
            .filter(|l| l.starts_with("HASH "))
            .map(|l| {
                let num = |k: &str| {
                    field(l, k)
                        .and_then(|v| v.parse().ok())
                        .ok_or(format!("no {k} in {l:?}"))
                };
                let hash = field(l, "hash")
                    .and_then(|v| u64::from_str_radix(v, 16).ok())
                    .ok_or(format!("no hash in {l:?}"))?;
                Ok(HashLine {
                    k: num("k")?,
                    start: num("start")?,
                    cycles: num("cycles")?,
                    fetches: num("fetches")?,
                    hash,
                })
            })
            .collect()
    }
}

/// The testbench's `IMAGE` line: the FNV-1a hash of the memory it loaded.
pub fn image_line(log: &str) -> Option<u64> {
    let l = log.lines().find(|l| l.starts_with("IMAGE "))?;
    u64::from_str_radix(field(l, "hash")?, 16).ok()
}

/// FNV-1a (64-bit) over the memory words, as the testbench computes it:
/// every word of the memory, the words past the image zero.
pub fn image_hash(words: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let n = crate::memory_map::MEMORY_BYTES / 4;
    for i in 0..n {
        h = (h ^ u64::from(words.get(i).copied().unwrap_or(0))).wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// The words of a `$readmemh` file in order: hex words, `//` comments to
/// the end of the line (`$writememh` writes the start address as one); an
/// `@` address is an error (the flow's files have none).
pub fn hex_words(text: &str) -> Result<Vec<u32>, String> {
    text.lines()
        .flat_map(|l| l.split("//").next().unwrap_or("").split_whitespace())
        .map(|w| u32::from_str_radix(w, 16).map_err(|e| format!("hex word {w:?}: {e}")))
        .collect()
}

fn scaled_row(rows: &[(PowerRow, f64)]) -> PowerRow {
    let mut out = PowerRow::default();
    for (r, w) in rows {
        out.internal += r.internal * w;
        out.switching += r.switching * w;
        out.leakage += r.leakage * w;
        out.total += r.total * w;
    }
    out
}

/// The whole-run estimate from the windows of a `cycles`-cycle run that
/// retired `retired` instructions: window `k` stands for stratum `k`
/// ([`strata`]). Power is the stratum-weighted mean of the windows'
/// power; every toggle count (data, clock, each clock net) is the sum of
/// each window's count scaled by its stratum over its window; the window
/// is the whole run. So energy, α_CMOS and clock-gate duty are
/// stratum-weighted means of the windows'. `None` without windows or when
/// their count is not the schedule's.
pub fn estimate(windows: &[Run], cycles: u64, retired: u64) -> Option<Run> {
    let n = windows.len() as u64;
    if n == 0 || n != self::windows(cycles) {
        return None;
    }
    let strata = strata(cycles, n);
    let weights: Vec<f64> = strata.iter().map(|&l| l as f64 / cycles as f64).collect();
    let first = &windows[0];
    let mut power = Power {
        groups: Vec::new(),
        total: scaled_row(
            &windows
                .iter()
                .zip(&weights)
                .map(|(r, &w)| (r.power.total, w))
                .collect::<Vec<_>>(),
        ),
    };
    for (name, _) in &first.power.groups {
        let rows: Vec<(PowerRow, f64)> = windows
            .iter()
            .zip(&weights)
            .map(|(r, &w)| (r.power.group(name).unwrap_or_default(), w))
            .collect();
        power.groups.push((name.clone(), scaled_row(&rows)));
    }
    let mut toggles = Toggles {
        data_nets: first.toggles.data_nets,
        clock_nets: first.toggles.clock_nets,
        timescale_s: 1e-12,
        time: (0, cycles * u64::from(design::PERIOD_PS)),
        ..Toggles::default()
    };
    let (mut data, mut clock) = (0.0, 0.0);
    let mut by_net: std::collections::HashMap<String, f64> = Default::default();
    for (r, &l) in windows.iter().zip(&strata) {
        let scale = l as f64 / r.periods();
        data += r.toggles.data_toggles as f64 * scale;
        clock += r.toggles.clock_toggles as f64 * scale;
        for (net, &t) in &r.toggles.clock_by_net {
            *by_net.entry(net.clone()).or_default() += t as f64 * scale;
        }
    }
    toggles.data_toggles = data.round() as u64;
    toggles.clock_toggles = clock.round() as u64;
    toggles.clock_by_net = by_net
        .into_iter()
        .map(|(k, v)| (k, v.round() as u64))
        .collect();
    Some(Run {
        power,
        toggles,
        cycles,
        retired,
    })
}

/// The relative standard error of the estimate's energy from the spread
/// of the windows' energy per cycle (sample standard deviation over √n);
/// an approximation for one window per stratum, which has no
/// within-stratum spread of its own. `None` for fewer than two windows.
pub fn relative_se(windows: &[Run]) -> Option<f64> {
    let n = windows.len();
    if n < 2 {
        return None;
    }
    let e: Vec<f64> = windows.iter().map(|r| r.energy() / r.periods()).collect();
    let mean = e.iter().sum::<f64>() / n as f64;
    let var = e.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    Some(var.sqrt() / (n as f64).sqrt() / mean)
}

/// Whether a workload of `cycles` RTL cycles is sampled by default: the
/// ones too long for a full gate-level run ([`mix::gate_level`]).
pub fn by_default(cycles: u64) -> bool {
    !mix::gate_level(cycles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_encodings() {
        // from LLVM's assembler (`llvm-mc -triple=riscv32 -show-encoding`)
        let s = stub(0x1234);
        assert_eq!(s.len(), STUB_WORDS);
        assert_eq!(s[0], 0x1000_1fb7, "lui t6, 0x10001");
        assert_eq!(s[1], 0x004f_a083, "lw ra, 4(t6)");
        assert_eq!(s[31], 0x07cf_af83, "lw t6, 124(t6)");
        // jal zero, 0x1234 - 128 = 4532
        assert_eq!(s[32], 0x1b40_106f, "jal zero, 4532");
        assert_eq!(stub(0)[32], 0xf81f_f06f, "jal zero, -128");
    }

    #[test]
    fn schedule_fills_the_strata() {
        let t = 65_842_659;
        let tr = triggers(t);
        assert_eq!(tr.len() as u64, WINDOWS);
        let st = strata(t, WINDOWS);
        assert_eq!(st.iter().sum::<u64>(), t);
        let mut at = 0;
        for (k, (&trig, &l)) in tr.iter().zip(&st).enumerate() {
            assert!(trig >= at, "window {k} starts in its stratum");
            assert!(
                trig + WARMUP_CYCLES + WINDOW_CYCLES + STRATUM_SLACK <= at + l,
                "window {k} ends in its stratum"
            );
            at += l;
        }
        // a short workload gets fewer windows, never an overlap
        assert_eq!(windows(17_826), 2);
        assert_eq!(windows(5_000), 0);
    }

    fn run(power: f64, data: u64, gclk: u64, periods: u64) -> Run {
        let row = PowerRow {
            internal: power / 2.0,
            switching: power / 2.0,
            leakage: 0.0,
            total: power,
        };
        Run {
            power: Power {
                groups: vec![("Clock".into(), row)],
                total: row,
            },
            toggles: Toggles {
                data_nets: 100,
                data_toggles: data,
                clock_nets: 2,
                clock_toggles: 2 * gclk,
                clock_by_net: [("g".to_string(), gclk)].into_iter().collect(),
                time: (0, periods * u64::from(design::PERIOD_PS)),
                timescale_s: 1e-12,
            },
            cycles: periods,
            retired: 0,
        }
    }

    #[test]
    fn estimate_weights_every_window_by_its_stratum() {
        let cycles = 2 * (WARMUP_CYCLES + WINDOW_CYCLES + STRATUM_SLACK) + 1;
        let w = [
            run(1.0e-3, 1_000, 5_000, WINDOW_CYCLES),
            run(3.0e-3, 9_000, 1_000, WINDOW_CYCLES),
        ];
        let st = strata(cycles, 2);
        let e = estimate(&w, cycles, 10).expect("two windows for two strata");
        let period = f64::from(design::PERIOD_PS) * 1e-12;
        let energy = (1.0e-3 * st[0] as f64 + 3.0e-3 * st[1] as f64) * period;
        assert!((e.energy() - energy).abs() < 1e-18 * energy.max(1.0));
        let scale = |l: u64| l as f64 / WINDOW_CYCLES as f64;
        let data = (1_000.0 * scale(st[0]) + 9_000.0 * scale(st[1])).round() as u64;
        assert_eq!(e.toggles.data_toggles, data);
        let gclk = (5_000.0 * scale(st[0]) + 1_000.0 * scale(st[1])).round() as u64;
        assert_eq!(e.toggles.clock_by_net["g"], gclk);
        assert_eq!(e.periods().round() as u64, cycles);
        // a window short of the schedule gives no estimate
        assert!(estimate(&w[..1], cycles, 10).is_none());
    }

    #[test]
    fn hash_lines() {
        let log = "IMAGE hash=00000000000000ff\nHASH k=3 start=120 cycles=6000 fetches=812 hash=deadbeef01234567\n";
        let h = HashLine::parse_all(log).unwrap();
        assert_eq!(
            h,
            vec![HashLine {
                k: 3,
                start: 120,
                cycles: 6000,
                fetches: 812,
                hash: 0xdead_beef_0123_4567
            }]
        );
        assert_eq!(image_line(log), Some(0xff));
        assert!(HashLine::parse_all("ERROR x\n").is_err());
        // as $writememh writes them
        assert_eq!(
            hex_words("// 0x00000000\n00015624\nfffff800\n").unwrap(),
            vec![0x15624, 0xffff_f800]
        );
        assert!(hex_words("@10\n00000000\n").is_err());
    }
}

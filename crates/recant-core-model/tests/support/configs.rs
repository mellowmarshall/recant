//! The three configurations a row is read in (#363, #392), and the data
//! banks held as each holds its contexts: shared by `table_rom.rs` (#392,
//! crc32's input) and `chacha.rs` (#401, ChaCha20's state and the run's
//! other words).

#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Baseline, Gating, Hold, Prices};
#[cfg(feature = "opt-in")]
use recant_core_model::events::Events;
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Row, Workload};

/// The configurations of each row: as run (clocked, every context held),
/// as run with the idle contexts stopped (#363), and a full barrel.
pub const CONFIGS: [&str; 3] = ["as run", "idle stopped", "full barrel"];

/// `w`'s core rows at `p` and `eta` against `b`, in [`CONFIGS`]' order.
#[cfg(feature = "opt-in")]
pub fn rows(w: &Workload, b: &Baseline, p: &Prices, eta: f64) -> [Row; 3] {
    [
        w.row(b, p, eta, Gating::Clocked, Hold::All),
        w.row(b, p, eta, Gating::Clocked, Hold::Stopped),
        w.full_barrel(b, p, eta),
    ]
}

/// M against `b` of a core energy per run `run` with `extra` joules per
/// run added (each end with the same end), low to high.
#[cfg(feature = "opt-in")]
pub fn m_plus(b: &Baseline, run: (f64, f64), extra: (f64, f64)) -> (f64, f64) {
    (b.energy / (run.1 + extra.1), b.energy / (run.0 + extra.0))
}

/// The data banks of a run whose threads hold `words` each, held as the
/// configuration `cfg` of [`CONFIGS`] holds its contexts, at `p` and `eta`
/// (joules per run, low and high): as run, every bank every cycle of the
/// run (`Ledger::hold_mem`); idle stopped, each thread's bank until its
/// context is released (the host took its result; its stop charge left
/// out); a full barrel, every one of the N contexts holding a bank of the
/// run's mean words per thread, one cycle per instruction.
#[cfg(feature = "opt-in")]
pub fn banks_held(
    ev: &Events,
    words: &[usize],
    n: u64,
    p: &Prices,
    eta: f64,
    cfg: usize,
) -> (f64, f64) {
    let h = p.hold_at(eta);
    let bits = |w: usize| (w * 32) as f64;
    let bit_cycles = match cfg {
        0 => ev.cycles as f64 * words.iter().copied().map(bits).sum::<f64>(),
        1 => {
            assert!(
                ev.released_ended.is_empty(),
                "each context released once, to the end"
            );
            let held =
                |(k, w): (usize, &usize)| bits(*w) * (ev.cycles - ev.released_open[k]) as f64;
            words.iter().enumerate().map(held).sum()
        }
        _ => {
            let mean = words.iter().copied().map(bits).sum::<f64>() / words.len() as f64;
            ev.retired as f64 * n as f64 * mean
        }
    };
    (h.0 * bit_cycles, h.1 * bit_cycles)
}

/// `x` as a range, low to high, times `k`, to `p` places.
pub fn f(x: (f64, f64), k: f64, p: usize) -> String {
    let (a, b) = (x.0.min(x.1) * k, x.0.max(x.1) * k);
    format!("{a:.p$}–{b:.p$}")
}

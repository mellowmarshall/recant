//! Recant's crc32 by table (#388): the program `programs/crc32_table.rc`,
//! its data memory (the input, then the two tables built from
//! `recant_workloads::crc32::TABLE`), its run on the core, and its pinned
//! rows against Baseline A's table-driven crc32 (#341), shared by
//! `table_crc.rs` (the tables in the data banks) and `table_rom.rs` (the
//! tables in the read-only region, #392).

use recant_backend::{Compiled, compile_mem};
use recant_core_model::events::{Bits, Events};
use recant_core_model::lockstep::there_and_back_on;
use recant_core_model::mem::Rom;

use recant_core_model::uop::Class;
use recant_emu::encoding::decode;
use recant_emu::machine::{Dir as EmuDir, Machine, Res, Trap};
use recant_emu::step::run_seen;
use recant_mir::ir::Module;
use recant_mir::wf::Checked;
use recant_workloads::crc32::{TABLE, checksum};

use super::{bits, core, timing};

/// The program (its layout and contract are in its header).
pub const SRC: &str = include_str!("../programs/crc32_table.rc");

/// The program's data memory: the input's 256 words, then T2 at 256 and
/// INV at 512 (the bases the program holds in `t` and `u`).
pub const MSIZE: u32 = 768;
pub const T2: usize = 256;
pub const INV: usize = 512;

/// The R-MIR runs' fuel and loop budget (one return to the loop's top per
/// byte, at most 256 bytes).
pub const FUEL: u32 = 4;
pub const BUDGET: u32 = 256;

/// The step limit of each run.
pub const LIMIT: u64 = 100_000;

/// The read-only region of #392 for this program: the two tables, T2 and
/// INV, the data addresses `T2..MSIZE` of every thread (the place [I]).
pub const TABLES: Rom = T2..MSIZE as usize;

pub fn module() -> Module {
    let p = recant_syntax::parse(SRC).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"))
}

pub fn compiled(c: &Checked) -> Compiled {
    compile_mem(c, MSIZE).unwrap_or_else(|e| panic!("{e}"))
}

/// The data memory for `input`: the bytes, T2 and INV, from `TABLE`.
pub fn memory(input: &[u8]) -> Vec<u32> {
    assert!(input.len() <= T2, "at most {T2} bytes");
    let mut m = vec![0u32; MSIZE as usize];
    for (w, b) in m.iter_mut().zip(input) {
        *w = u32::from(*b);
    }
    // the top byte is a permutation of the index: each slot once
    let mut seen = [false; 256];
    for (x, t) in (0u32..).zip(TABLE) {
        m[T2 + x as usize] = t ^ (x << 24);
        let top = (t >> 24) as usize;
        assert!(!seen[top], "TABLE's top byte repeats at {x}");
        seen[top] = true;
        m[INV + top] = x;
    }
    m
}

/// The store with `n` and `crc` set, every other variable 0, and the
/// memory for `input`.
pub fn store(m: &Module, input: &[u8], crc: u32) -> Vec<u32> {
    let mut s: Vec<u32> = m
        .vars
        .iter()
        .map(|v| match v.as_str() {
            "n" => input.len() as u32,
            "crc" => crc,
            _ => 0,
        })
        .collect();
    s.extend(memory(input));
    s
}

/// Baseline A's crc32 inputs (`recant_baseline::suite`).
pub fn baseline_inputs() -> Vec<&'static [u8]> {
    recant_baseline::suite::checksum::CRC32.to_vec()
}

/// The emulator's run of `m`: its steps by class and the end machine.
pub fn tally(m: Machine) -> ([u64; 6], Res) {
    let (by, _, end) = by_pc(m);
    (by, end)
}

/// The emulator's run of `m`: its steps by class, by program index, and
/// the end machine.
pub fn by_pc(m: Machine) -> ([u64; 6], Vec<u64>, Res) {
    let mut by = [0u64; 6];
    let mut at = vec![0u64; m.prog.len()];
    let end = run_seen(LIMIT, Res::Run(m), |m| {
        by[Class::of(decode(m.prog[m.pc as usize])).index()] += 1;
        at[m.pc as usize] += 1;
    });
    (by, at, end)
}

/// Baseline A's crc32 inputs through the program on a core of shape
/// `timing()`, each input a whole run in a thread of its own; the host
/// takes each result as its thread halts. Every run's stop and machine
/// equal to the emulator's, its `crc` the checksum; then the same runs
/// there and back in lockstep with the emulator. The core's data
/// addresses `rom` are its read-only region (#392; empty for none); with
/// dual issue if `dual` (#404). The
/// core's events, the bits it held, the instructions retired per run, and
/// each thread's data-bank words (`Thread::touched`).
pub fn on_core(
    p: &Compiled,
    m: &Module,
    rom: Rom,
    dual: bool,
) -> (Events, Bits, Vec<u64>, Vec<usize>) {
    let t = timing();
    let chains = baseline_inputs();
    assert!(chains.len() <= t.threads);
    let starts: Vec<Machine> = chains
        .iter()
        .map(|i| p.load(&store(m, i, 0), EmuDir::Forward))
        .collect();
    let emus: Vec<(u64, Res)> = starts
        .iter()
        .map(|s| {
            // the steps but the one that halts
            let (by, end) = tally(s.clone());
            (by.iter().sum::<u64>() - 1, end)
        })
        .collect();
    let mut core = core(t, starts.clone(), dual).with_rom(rom.clone());
    // run to each halt in turn, so a finished run's context is released
    let mut order: Vec<usize> = (0..chains.len()).collect();
    order.sort_by_key(|&k| emus[k].0);
    let mut done = 0;
    for &k in &order {
        // the halt too
        core.run(emus[k].0 + 1 - done, |_, _| {})
            .expect("no invariant fails");
        done = emus[k].0 + 1;
        let model = core.take(k);
        assert_eq!(model.trap(), Some(Trap::THalt), "input {k}");
        assert_eq!(model, emus[k].1, "input {k}");
        let crc = p.store(model.machine())[0];
        assert_eq!(crc, checksum(chains[k]), "input {k}");
    }
    let lockstep = super::core(t, starts.clone(), dual).with_rom(rom);
    let r = there_and_back_on(lockstep, LIMIT).expect("there and back");
    assert_eq!(r.events.passes, r.emu_classes);
    assert_eq!(r.events.mem_accesses + r.events.rom_reads, r.emu_mem);
    for (k, leg) in r.legs.iter().enumerate() {
        assert_eq!(leg[0].retired, emus[k].0, "input {k}");
        assert_eq!(
            leg[1].retired, leg[0].retired,
            "input {k} back to its start"
        );
    }
    let touched: Vec<usize> = core.threads.iter().map(|t| t.touched).collect();
    let nregs = starts[0].regs.len();
    let bits = bits(
        &t,
        Bits::of(&t, nregs, &touched, starts[0].prog.len()),
        nregs,
        dual,
    );
    (
        core.events.clone(),
        bits,
        emus.iter().map(|e| e.0).collect(),
        touched,
    )
}

/// `x` is `want` within one part in 10^4, at both ends.
pub fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// crc32 by table in Recant (#388, the tables in the data banks) against
/// Baseline A's table-driven crc32 (#341), by pick (stage2-10MHz, then stage2-1MHz) and η in the sets'
/// order, low and high: core nJ per run (clocked, every context held);
/// then on the whole run, and then against RV32's byte loop alone (as
/// #341 reads it: Recant's whole run), M as run (clocked), M as run with
/// the idle contexts stopped, and M with a full barrel.
pub const AGAINST_TABLE: [[(f64, f64); 7]; 6] = [
    // stage2-10MHz, η 0.9468
    [
        (62.5747, 67.7585),
        (0.145236, 0.157268),
        (0.35467, 0.390538),
        (0.595183, 0.644489),
        (0.117454, 0.127184),
        (0.286825, 0.315831),
        (0.48133, 0.521204),
    ],
    // stage2-10MHz, η 0.9795
    [
        (27.003, 29.0699),
        (0.338529, 0.364441),
        (0.82301, 0.902352),
        (1.3873, 1.49349),
        (0.273771, 0.294727),
        (0.665576, 0.729741),
        (1.12192, 1.2078),
    ],
    // stage2-10MHz, η 0.985
    [
        (21.02, 22.5626),
        (0.436163, 0.468174),
        (1.05799, 1.1575),
        (1.78741, 1.91859),
        (0.352729, 0.378617),
        (0.855608, 0.936077),
        (1.4455, 1.55158),
    ],
    // stage2-1MHz, η 0.9636
    [
        (37.0216, 39.5569),
        (0.248781, 0.265818),
        (0.605772, 0.655571),
        (1.01951, 1.08933),
        (0.201191, 0.214969),
        (0.489893, 0.530166),
        (0.824488, 0.880951),
    ],
    // stage2-1MHz, η 0.9793
    [
        (24.6904, 26.1445),
        (0.376408, 0.398576),
        (0.913984, 0.978911),
        (1.54253, 1.63338),
        (0.304404, 0.322332),
        (0.739147, 0.791654),
        (1.24746, 1.32093),
    ],
    // stage2-1MHz, η 0.984
    [
        (20.9989, 22.1294),
        (0.444703, 0.468645),
        (1.07821, 1.14849),
        (1.82241, 1.92052),
        (0.359636, 0.378997),
        (0.871958, 0.928792),
        (1.4738, 1.55314),
    ],
];

/// crc32 as run (#338's step form) against Baseline A's table-driven
/// crc32 (#341), the whole run, by pick and η as [`AGAINST_TABLE`]: M as run
/// (clocked, every context held), M as run with the idle contexts
/// stopped, and M with a full barrel, low and high. Checked by
/// `lifted.rs`'s `tier2_crc32_optimized_on_core_against_baseline_a`; read
/// beside the table form by `table_rom.rs` (the step form needs no data
/// memory).
#[allow(clippy::type_complexity)]
pub const STEP_AGAINST_TABLE: [((f64, f64), (f64, f64), (f64, f64)); 6] = [
    // stage2-10MHz, η 0.9468
    (
        (0.0967394, 0.104753),
        (0.237538, 0.261617),
        (0.406708, 0.440401),
    ),
    // stage2-10MHz, η 0.9795
    (
        (0.225488, 0.242748),
        (0.55179, 0.605186),
        (0.947989, 1.02055),
    ),
    // stage2-10MHz, η 0.985
    (
        (0.290521, 0.311842),
        (0.709712, 0.776758),
        (1.2214, 1.31104),
    ),
    // stage2-1MHz, η 0.9636
    (
        (0.165708, 0.177057),
        (0.405788, 0.439229),
        (0.696666, 0.744375),
    ),
    // stage2-1MHz, η 0.9793
    (
        (0.250718, 0.265485),
        (0.61256, 0.656208),
        (1.05406, 1.11614),
    ),
    // stage2-1MHz, η 0.984
    (
        (0.296209, 0.312156),
        (0.722822, 0.770093),
        (1.24531, 1.31236),
    ),
];

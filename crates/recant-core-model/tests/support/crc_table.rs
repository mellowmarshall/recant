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
    [
        (60.499383620912624, 65.81190819307818),
        (0.1495322088386891, 0.16266281424722306),
        (0.3653150484927269, 0.40409078742231286),
        (0.6134521854684238, 0.6673201691419492),
        (0.12092806935632709, 0.13154691043321307),
        (0.2954336317515054, 0.3267919276199109),
        (0.49610441126528837, 0.5396679439406121),
    ],
    [
        (28.109910752970862, 30.413798078733716),
        (0.3235702418528627, 0.3500900478298364),
        (0.787369649135271, 0.8673713872662905),
        (1.3274389080369668, 1.4362357556266605),
        (0.26167422358240844, 0.28312103401479766),
        (0.6367530599538739, 0.701451199655476),
        (1.0735120251620882, 1.161497034099321),
    ],
    [
        (21.323545009211575, 22.99705119763291),
        (0.4279244288942982, 0.46150862793915265),
        (1.03883719911215, 1.1415997839651153),
        (1.7555493773500244, 1.893327722639484),
        (0.3460664121695724, 0.3732262620969819),
        (0.8401171750207121, 0.9232222203139346),
        (1.4197288899253695, 1.5311515019790538),
    ],
    [
        (35.91193287767303, 38.533829210337615),
        (0.25538598685022246, 0.27403147676627265),
        (0.6221377310353698, 0.6761597844166561),
        (1.0477146896177196, 1.124207350476288),
        (0.20653299092086422, 0.22161176970211785),
        (0.5031284916615744, 0.5468166219232677),
        (0.8472964830500999, 0.9091567997630945),
    ],
    [
        (25.221378223196094, 26.849556068021435),
        (0.36652375089809786, 0.3901848627347904),
        (0.8907561181765047, 0.959374904741004),
        (1.5036546156893749, 1.600723741328321),
        (0.29641112047746637, 0.3155460787279798),
        (0.7203626461147472, 0.7758552884375148),
        (1.2160192848498832, 1.294519977435034),
    ],
    [
        (20.915460376253957, 22.143390496810717),
        (0.44442155330356414, 0.4705131908630052),
        (1.0782745970876648, 1.1540752532786218),
        (1.8232284218943742, 1.9302687191493684),
        (0.35940778805264906, 0.3805083347570182),
        (0.8720105606307709, 0.9333112468194141),
        (1.4744615542536152, 1.5610260248175294),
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
    (
        (0.09767268973328733, 0.10624944759728364),
        (0.23983044798857803, 0.2653434845997455),
        (0.410866516792512, 0.44694520612292354),
    ),
    (
        (0.21135229717306478, 0.228674724234717),
        (0.5174251555276536, 0.5701826722233284),
        (0.8890671731547324, 0.9619350883175908),
    ),
    (
        (0.2795152315162804, 0.3014520374975768),
        (0.6830838641045592, 0.7509427820030973),
        (1.1757989861561835, 1.2680775861179565),
    ),
    (
        (0.16681513935743628, 0.17899415527406806),
        (0.40851787722942906, 0.44407387289307076),
        (0.7017187244787115, 0.7529505464065324),
    ),
    (
        (0.23940902685367202, 0.2548641883410742),
        (0.5851723429543917, 0.6303799157677558),
        (1.0070896298715308, 1.0721027710488091),
    ),
    (
        (0.29029096021333933, 0.30733371267295057),
        (0.7085888909491068, 0.7585623462705005),
        (1.2211277891998131, 1.2928192349740464),
    ),
];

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
        (64.27031763832989, 69.54288828601256),
        (0.14150979694036322, 0.15311889471868692),
        (0.3457174540525313, 0.38038995601579195),
        (0.5803364651778898, 0.627945767955818),
        (0.11444027124259544, 0.12382865513797386),
        (0.279584877305313, 0.3076248477888208),
        (0.4693234244051364, 0.5078255044121701),
    ],
    [
        (29.74627387506838, 32.02862505528046),
        (0.30725639901852564, 0.33083135189742746),
        (0.7477770587326767, 0.8198100797644436),
        (1.2600688882681734, 1.3567505676733318),
        (0.24848106919072058, 0.26754634990149656),
        (0.604734168804031, 0.6629879338686014),
        (1.0190292720053657, 1.097216633266147),
    ],
    [
        (22.34048530755483, 23.981401396953025),
        (0.4103596715265504, 0.4405007261266653),
        (0.9963323534486999, 1.0898824953275084),
        (1.6828988972801717, 1.8065083820053605),
        (0.3318616317166504, 0.3562369791382052),
        (0.8057431163193217, 0.8813979744483738),
        (1.3609757800710565, 1.4609399045766522),
    ],
    [
        (38.06712099662225, 40.66523991257536),
        (0.24200029364530468, 0.2585170546749045),
        (0.5895510945856947, 0.6379360745691517),
        (0.9924513922192546, 1.060187188039423),
        (0.19570785800242368, 0.20906511420054485),
        (0.47677537975826, 0.5159047570388163),
        (0.8026045473623832, 0.857383106968118),
    ],
    [
        (26.66528474957028, 28.275138868785213),
        (0.3480442676398003, 0.36905662521224686),
        (0.8459260064892528, 0.9075662783716241),
        (1.4273413175246885, 1.5135137068737212),
        (0.281466592803571, 0.2984594791763116),
        (0.6841081234438746, 0.733957176910178),
        (1.1543040203932162, 1.2239924223551089),
    ],
    [
        (22.025916897321522, 23.23364947855333),
        (0.423566689730948, 0.44679184280390716),
        (1.0277878366287394, 1.09606672370113),
        (1.7370613257904057, 1.832308464356061),
        (0.34254226852269515, 0.3613246629207336),
        (0.8311814541943149, 0.8863992166789851),
        (1.4047774329875753, 1.4818046679084784),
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
        (0.09734026940163551, 0.10532581336880119),
        (0.23901628645525577, 0.2630399709204534),
        (0.40946816906450584, 0.4430598787168371),
    ),
    (
        (0.21135229717306478, 0.22756878757853313),
        (0.5174251555276536, 0.5674331942212228),
        (0.8890671731547324, 0.9572828939021385),
    ),
    (
        (0.28227389086562665, 0.30300700219968535),
        (0.6897759396371695, 0.7548012170059181),
        (1.1874034659854793, 1.2746186461894586),
    ),
    (
        (0.16646461438027696, 0.1778259900802311),
        (0.40766324376841767, 0.4411964469877836),
        (0.7002442183828163, 0.7480365836034124),
    ),
    (
        (0.23940902685367202, 0.2538627861769747),
        (0.5851723429543917, 0.6279282582181764),
        (1.0070896298715308, 1.0678903077676654),
    ),
    (
        (0.29135859551367405, 0.30733446931108205),
        (0.7111749477462886, 0.7585641908488758),
        (1.225618866472806, 1.2928224178215177),
    ),
];

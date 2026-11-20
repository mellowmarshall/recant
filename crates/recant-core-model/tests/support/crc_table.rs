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
        (64.37381929643328, 69.26714395086285),
        (0.142073130761405, 0.15287270675495332),
        (0.346970465919051, 0.3796466501719515),
        (0.5822199547196976, 0.6264769413311571),
        (0.11489584447267588, 0.12362956067274607),
        (0.280598199499077, 0.3070237295325268),
        (0.47084661968000424, 0.5066376508432374),
    ],
    [
        (29.382830274465668, 31.47294002694298),
        (0.31268130627692975, 0.3349234879034797),
        (0.7606245911222383, 0.8296128978524258),
        (1.2813773794284875, 1.3725265074168398),
        (0.2528682414681236, 0.2708556978379618),
        (0.6151240861330699, 0.67091556280445),
        (1.0362616443278592, 1.109974780492623),
    ],
    [
        (22.033625683644978, 23.534972431637023),
        (0.41814368079612363, 0.44663552614060853),
        (1.0147031197349703, 1.1045807792469977),
        (1.7135653560580355, 1.8303257935696513),
        (0.33815663143698954, 0.36119824820080315),
        (0.8205997235803802, 0.8932846115216777),
        (1.3857760266721282, 1.4802012638510398),
    ],
    [
        (37.893363858019676, 40.28410252584873),
        (0.24428991544953535, 0.2597024649717729),
        (0.5948954905763657, 0.640611492406703),
        (1.0011074067929597, 1.064268497400741),
        (0.1975594961644765, 0.21002376638463752),
        (0.481097441834697, 0.518068391992979),
        (0.8096047457734666, 0.8606836992976443),
    ],
    [
        (26.409766819066917, 27.879804047609408),
        (0.3529795253652018, 0.3726272960840815),
        (0.8575350345795447, 0.915921162992248),
        (1.446520690954863, 1.52703784516258),
        (0.2854577810107386, 0.3013471134739073),
        (0.6934964509819024, 0.740713848765115),
        (1.1698145556711177, 1.2349295170832681),
    ],
    [
        (21.73713078252749, 22.83253777025683),
        (0.4310077179777859, 0.4527276437012694),
        (1.0453157251882776, 1.110030086356901),
        (1.766282566590955, 1.855291474211065),
        (0.34855989634284396, 0.36612499957178857),
        (0.8453564185037392, 0.8976915161828748),
        (1.4284089185494504, 1.500391238864314),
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
        (0.09783975277547058, 0.1052769637359523),
        (0.24023961226350243, 0.2629181399977317),
        (0.41156927833633794, 0.44285438956168),
    ),
    (
        (0.2153303833011378, 0.23064763252247988),
        (0.5271094302223396, 0.5750873407066275),
        (0.9058012509753101, 0.9702342552429383),
    ),
    (
        (0.2879578575798638, 0.3075789857247968),
        (0.7035613201554916, 0.766145081876586),
        (1.21131344135137, 1.293850992006133),
    ),
    (
        (0.16823212668736426, 0.17884609730104675),
        (0.4119725475192833, 0.4437091912749986),
        (0.7076793737674371, 0.7523277309212134),
    ),
    (
        (0.24308206141055944, 0.2566126496324285),
        (0.5940925549588059, 0.634660070136187),
        (1.02254048843361, 1.0794577870976856),
    ),
    (
        (0.2968167755948542, 0.3117743692770545),
        (0.7243936356860037, 0.7693861262347698),
        (1.248579055693606, 1.311499145562994),
    ),
];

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
        (64.29970750905727, 69.18786371285111),
        (0.14223592797781542, 0.15304890770481025),
        (0.3474855959019079, 0.3802164663434023),
        (0.5833143531308248, 0.6276587488439281),
        (0.11502750007537173, 0.12377205599766924),
        (0.28101478984291156, 0.3074845450988634),
        (0.4717316697169967, 0.5075933894227723),
    ],
    [
        (29.34902115560367, 31.436917433344554),
        (0.3130395981369927, 0.33530930888034194),
        (0.7617501477065567, 0.8308539375068098),
        (1.2837859835251577, 1.3751148207700867),
        (0.25315799538294903, 0.27116771480214275),
        (0.6160343340706212, 0.6719192029604061),
        (1.0382095045615582, 1.112067973251081),
    ],
    [
        (22.008281388577448, 23.50803529940441),
        (0.4186228187367631, 0.44714986264704853),
        (1.0162016203397524, 1.106229785260611),
        (1.7167863435694228, 1.8337767158462372),
        (0.33854411468602924, 0.3616141968529786),
        (0.8218115747693177, 0.8946181778157353),
        (1.388380868827527, 1.4829920563608763),
    ],
    [
        (37.849779337079596, 40.237995048996446),
        (0.2445698397252882, 0.26000151579111713),
        (0.5957773819523335, 0.641569380748304),
        (1.0029891876327963, 1.0662750133031387),
        (0.19778587349478982, 0.21026561152625337),
        (0.48181063548244707, 0.518843045084165),
        (0.8111265592053717, 0.8623063871191791),
    ],
    [
        (26.37940910991588, 27.84789400520628),
        (0.3533839937109852, 0.37305611960431745),
        (0.8588040581869101, 0.9172870104160441),
        (1.449239714810041, 1.5299157686968414),
        (0.28578487827326954, 0.30169390698949466),
        (0.6945227220174078, 0.741818422109398),
        (1.1720134552118529, 1.2372569202525001),
    ],
    [
        (21.712155017483724, 22.8064046149744),
        (0.4315015964216702, 0.4532484220048876),
        (1.0468607076840604, 1.1116822297455684),
        (1.769602646603344, 1.8587871141149688),
        (0.34895930037211276, 0.36654615776445026),
        (0.8466058600244345, 0.8990276197009263),
        (1.4310938977196561, 1.5032181949296792),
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

//! #732 Stage 1: RFC 8439 ChaCha20's block written directly in reversible
//! R-MIR (`vetted`: RFC 8439 ChaCha20, no custom cipher), register-resident
//! and in place (`support::chacha_reg_src`), compiled by `recant-backend`.
//! Tier 1: what the backend makes of it (the 960 quarter-round steps each
//! one register instruction, no erasure, no park, no data-memory statement;
//! all 28 words in registers, r29 the four 32-bit constant adds' one
//! temporary, #1046: no spill, no `EXCH`, no memory access); the RFC
//! 8439 §2.3.2 and A.1 blocks forward and back on R-MIR and PISA-T; Baseline
//! A's two blocks XORed into the §2.4.2 message give the RFC's ciphertext;
//! two mutants refused by §2.3.2; Baseline A's two blocks on the core in
//! lockstep there and back. Tier 2: those two blocks priced at every pick
//! and η against Baseline A's measured `chacha20` row and against the
//! lifted Rust `chacha20::block` (the scorecard's form) on the same core.

use crate::support;

use recant_backend::regs::Home;
#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Baseline, Gating, Hold, Prices, Tables};
#[cfg(feature = "opt-in")]
use recant_core_model::report::Workload;
use recant_emu::encoding::decode;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_workloads::chacha20::{block_words, encrypt};
use support::chacha::{baseline_a, emu};
#[cfg(feature = "opt-in")]
use support::chacha_reg::{OnCore, lifted, lifted_keystream, lifted_start};
use support::chacha_reg::{compile, on_core, program};
use support::chacha_reg_src::{Mutant, QR_STATEMENTS, STATEMENTS, VARS, X0, keystream, start};
#[cfg(feature = "opt-in")]
use support::configs::{CONFIGS, f, rows};

/// RFC 8439 §2.3.2's block (key 00..1f, counter 1, nonce
/// 000000090000004a00000000): the serialized state after the feedforward,
/// as the RFC prints it.
const RFC_2_3_2: [u32; 16] = [
    0xe4e7_f110,
    0x1559_3bd1,
    0x1fdd_0f50,
    0xc471_20a3,
    0xc7f4_d1c7,
    0x0368_c033,
    0x9aaa_2204,
    0x4e6c_d4c3,
    0x4664_82d2,
    0x09aa_9f07,
    0x05d7_c214,
    0xa202_8bd9,
    0xd19c_12b5,
    0xb94e_16de,
    0xe883_d0cb,
    0x4e3c_50a2,
];

/// RFC 8439 A.1's test vector #1 (zero key, counter 0, zero nonce).
const RFC_A_1_1: [u32; 16] = [
    0xade0_b876,
    0x903d_f1a0,
    0xe56a_5d40,
    0x28bd_8653,
    0xb819_d2bd,
    0x1aed_8da0,
    0xccef_36a8,
    0xc70d_778b,
    0x7c59_41da,
    0x8d48_5751,
    0x3fe0_2477,
    0x374a_d8b8,
    0xf4b8_436a,
    0x1ca1_1815,
    0x69b6_87c3,
    0x8665_eeb2,
];

/// The first 16 and the last 2 bytes of RFC 8439 §2.4.2's ciphertext.
const RFC_2_4_2_HEAD: [u8; 16] = [
    0x6e, 0x2e, 0x35, 0x9a, 0x25, 0x68, 0xf9, 0x80, 0x41, 0xba, 0x07, 0x28, 0xdd, 0x0d, 0x69, 0x81,
];
const RFC_2_4_2_TAIL: [u8; 2] = [0x87, 0x4d];

/// The §2.3.2 inputs.
fn rfc_2_3_2() -> ([u8; 32], u32, [u8; 12]) {
    let key = core::array::from_fn(|i| i as u8);
    (key, 1, [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0])
}

/// The RFC blocks: §2.3.2 and A.1's five.
fn rfc_inputs() -> Vec<([u8; 32], u32, [u8; 12])> {
    let mut k1 = [0u8; 32];
    k1[31] = 1;
    let mut kff = [0u8; 32];
    kff[1] = 0xff;
    let mut n2 = [0u8; 12];
    n2[11] = 2;
    vec![
        rfc_2_3_2(),
        ([0; 32], 0, [0; 12]),
        ([0; 32], 1, [0; 12]),
        (k1, 1, [0; 12]),
        (kff, 2, [0; 12]),
        ([0; 32], 0, n2),
    ]
}

/// Baseline A's two blocks' start stores (counters 1 and 2).
fn baseline_a_starts() -> Vec<Vec<u32>> {
    let (key, counter, nonce, data) = baseline_a();
    let n = data.len().div_ceil(64) as u32;
    (0..n).map(|j| start(&key, counter + j, &nonce)).collect()
}

/// The program's instructions by mnemonic, sorted.
fn mix(p: &recant_backend::Compiled) -> Vec<(&'static str, usize)> {
    let mut m = std::collections::BTreeMap::new();
    for w in &p.program.machine.prog {
        *m.entry(decode(*w).mnemonic()).or_insert(0) += 1;
    }
    m.into_iter().collect()
}

/// The instructions of each statement of `main`'s one block, read from
/// the asm's statement labels (`main_b0_sJ`), in statement order.
fn per_statement(asm: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for line in asm.lines() {
        let t = line.trim();
        if let Some(j) = t
            .strip_prefix("main_b0_s")
            .and_then(|r| r.strip_suffix(':'))
        {
            assert_eq!(j.parse::<usize>(), Ok(out.len()), "statements in order");
            out.push(Vec::new());
        } else if t.starts_with("main_halt") {
            break;
        } else if !t.is_empty() && !t.starts_with(';') && !t.starts_with('.') && !t.ends_with(':') {
            out.last_mut().expect("a statement").push(t.to_string());
        }
    }
    out
}

/// What the backend makes of the block: 28 variables, the 960
/// quarter-round statements each one register instruction (`ADD`, `XOR`
/// or `ROTL`), no `BURN`, park, wake, `MXOR` or branch; the four 32-bit
/// constant adds of the feedforward need a temporary, which the 28
/// variables leave none of in the registers-only layout (r1..r28, the
/// condition register r29, r30 and r31 the calling convention's). With no
/// branch there is no condition, so the backend takes r29 as that
/// temporary (the scratch layout, #1046; #1042 spilled 7 inputs to the
/// frame, 18 `EXCH` a block): every variable stays in its register, and
/// the program has no data-memory instruction at all.
#[test]
fn the_block_compiles_to_one_register_instruction_per_quarter_round_step() {
    let (m, p) = program();
    let c = recant_mir::wf::check(m).expect("checked");
    recant_mir::park::check(&c).expect("no SParked possible");
    assert_eq!(m.vars.len(), VARS);
    assert_eq!(m.main.blocks.len(), 1);
    assert_eq!(m.main.blocks[0].body.len(), STATEMENTS);
    let l = p.layout;
    let spilled: Vec<&str> = (0..VARS)
        .filter(|&i| matches!(l.home(i), Home::Word(_)))
        .map(|i| m.vars[i].as_str())
        .collect();
    println!(
        "layout: {} variables, {} in registers, {} spilled {spilled:?}; {} PISA-T instructions {:?}",
        l.vars(),
        l.resident_vars(),
        spilled.len(),
        p.program.machine.prog.len(),
        mix(p)
    );
    assert!(
        l.is_scratch() && !l.is_spilled(),
        "r29 holds the constant adds' temporary"
    );
    assert_eq!(
        (l.vars(), l.resident_vars(), l.temp_regs()),
        (VARS, VARS, 1)
    );
    assert_eq!((spilled.len(), l.frame()), (0, 0), "no frame");
    assert_eq!(mix(p), MIX);
    assert!(recant_backend::scratch::plain(&p.program));
    let st = per_statement(&p.asm);
    assert_eq!(st.len(), STATEMENTS);
    let rounds = &st[16..16 + 80 * QR_STATEMENTS];
    for (j, code) in rounds.iter().enumerate() {
        assert_eq!(code.len(), 1, "round statement {j}: {code:?}");
        let op = code[0].split_whitespace().next().expect("a mnemonic");
        assert!(["ADD", "XOR", "ROTL"].contains(&op), "{code:?}");
    }
    let exch: usize = st
        .iter()
        .flatten()
        .filter(|i| i.starts_with("EXCH"))
        .count();
    let edges: usize = st[..16]
        .iter()
        .chain(&st[16 + 80 * QR_STATEMENTS..])
        .flatten()
        .filter(|i| i.starts_with("EXCH"))
        .count();
    assert_eq!((exch, edges), (EXCH, EXCH), "no EXCH");
    // the four 32-bit constant adds, and only they, name r29
    let r29 = |i: &String| {
        i.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == "r29")
    };
    let named: Vec<usize> = (0..STATEMENTS).filter(|&j| st[j].iter().any(r29)).collect();
    let feedforward = 16 + 80 * QR_STATEMENTS;
    assert_eq!(named, (feedforward..feedforward + 4).collect::<Vec<_>>());
}

/// The RFC 8439 blocks forward on PISA-T (the emulator) and R-MIR: `x` is
/// `block_words` (and RFC §2.3.2's and A.1 #1's printed words), the inputs
/// as they were, every other register and frame word 0 (`emu` takes only
/// a clean halt); backward from
/// there, the start again (`x` = 0). Baseline A's two blocks too, and the
/// keystream XOR the §2.4.2 message is the RFC's ciphertext.
#[test]
fn rfc_8439_blocks_run_forward_and_back_on_pisa_t_and_r_mir() {
    let (m, p) = program();
    let c = recant_mir::wf::check(m).expect("checked");
    for (j, (key, counter, nonce)) in rfc_inputs().iter().enumerate() {
        let s = start(key, *counter, nonce);
        let end = emu(p, &s, EmuDir::Forward);
        assert_eq!(
            keystream(&end),
            block_words(key, *counter, nonce),
            "block {j}"
        );
        assert_eq!(end[..X0], s[..X0], "block {j}: the inputs");
        assert_eq!(emu(p, &end, EmuDir::Backward), s, "block {j} back");
        assert_eq!(interp::run(&c, Dir::Forward, 1, 1, &s), Ok(end.clone()));
        assert_eq!(interp::run(&c, Dir::Backward, 1, 1, &end), Ok(s));
        match j {
            0 => assert_eq!(keystream(&end), RFC_2_3_2),
            1 => assert_eq!(keystream(&end), RFC_A_1_1),
            _ => {}
        }
    }
    let (key, counter, nonce, data) = baseline_a();
    let stream: Vec<u8> = baseline_a_starts()
        .iter()
        .flat_map(|s| keystream(&emu(p, s, EmuDir::Forward)))
        .flat_map(u32::to_le_bytes)
        .collect();
    let ct: Vec<u8> = data.iter().zip(&stream).map(|(d, k)| d ^ k).collect();
    assert_eq!(ct, encrypt(&key, counter, &nonce, data));
    assert_eq!(
        (ct.len(), &ct[..16], &ct[112..]),
        (114, &RFC_2_4_2_HEAD[..], &RFC_2_4_2_TAIL[..])
    );
}

/// Two deliberate bugs, each still a reversible program that runs back to
/// its start, are refused by RFC 8439 §2.3.2: the first rotation by 15
/// for 16, and the feedforward left out.
#[test]
fn rfc_8439_2_3_2_refuses_a_wrong_rotation_and_a_missing_feedforward() {
    let (key, counter, nonce) = rfc_2_3_2();
    let s = start(&key, counter, &nonce);
    for mutant in [Mutant::Rot15, Mutant::NoFeedforward] {
        let (_, p) = compile(mutant);
        let end = emu(&p, &s, EmuDir::Forward);
        assert_ne!(keystream(&end), RFC_2_3_2, "{mutant:?} is caught");
        assert_eq!(emu(&p, &end, EmuDir::Backward), s, "{mutant:?} back");
    }
}

/// Baseline A's two blocks on the core, a thread each, in lockstep with
/// the emulator there and back: the RFC's keystream blocks, and each block
/// back to its start in as many instructions.
#[test]
fn baseline_a_blocks_run_on_the_core_in_lockstep_there_and_back() {
    let (key, counter, nonce, _) = baseline_a();
    let r = on_core(&program().1, &baseline_a_starts(), keystream);
    for (j, ks) in r.keystream.iter().enumerate() {
        assert_eq!(*ks, block_words(&key, counter + j as u32, &nonce));
    }
    assert_eq!(r.back, r.retired);
    assert_eq!(r.retired, [RETIRED, RETIRED]);
    assert_eq!(r.mem, 2 * EXCH as u64);
}

/// Baseline A's `chacha20` row (its two blocks, a thread each) on the core:
/// the register-resident block against Baseline A's measured run (whole
/// run against whole run: the row also runs `encrypt`'s XOR, `Vec` and
/// output, harness work this program leaves to the host [I]) and against
/// the lifted Rust `chacha20::block` under its entry contract (the
/// scorecard's form) on the same core, at every pick and η: M as run,
/// idle stopped and with a full barrel, clocked, and as run with idle
/// datapath stages gated; MEM accesses apart.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn register_resident_chacha20_against_lifted_block_and_baseline_a() {
    let (key, counter, nonce, data) = baseline_a();
    let reg = on_core(&program().1, &baseline_a_starts(), keystream);
    let ls: Vec<Vec<u32>> = (0..2)
        .map(|j| lifted_start(&key, counter + j, &nonce))
        .collect();
    let lif = on_core(&lifted().compiled, &ls, lifted_keystream);
    assert_eq!(reg.keystream, lif.keystream, "the same keystream");
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = Baseline::of(&t, "chacha20").expect("Baseline A's chacha20 row");
    fn work(r: &OnCore, bytes: usize) -> Workload<'_> {
        Workload {
            name: "chacha20",
            how: "Baseline A's two blocks, a thread each",
            runs: 1.0,
            units: (bytes as f64, "byte"),
            events: &r.events,
            bits: r.bits,
        }
    }
    let (wr, wl) = (work(&reg, data.len()), work(&lif, data.len()));
    let sum = |r: &OnCore| r.retired.iter().sum::<u64>();
    println!(
        "PISA-T per run (2 blocks): register-resident {} ({:?} by block), lifted `chacha20::block` {} ({:?}); \
         cycles {} and {}; MEM accesses {} and {}; Baseline A's chacha20 {} RV32 instructions per run.",
        sum(&reg),
        reg.retired,
        sum(&lif),
        lif.retired,
        reg.events.cycles,
        lif.events.cycles,
        reg.events.mem_accesses,
        lif.events.mem_accesses,
        tb.retired
    );
    println!(
        "\n| pick | label | η | configuration | register-resident core nJ | M | lifted block core nJ | M | lifted / register-resident |\n|---|---|---|---|---|---|---|---|---|"
    );
    let mut got = Vec::new();
    for pr in &prices {
        for &eta in pr.etas() {
            let (a, b) = (rows(&wr, &tb, pr, eta), rows(&wl, &tb, pr, eta));
            let gated = |w: &Workload| w.row(&tb, pr, eta, Gating::Ideal, Hold::All);
            let all = a.iter().zip(&b).map(|(x, y)| (*x, *y));
            let names = CONFIGS.iter().copied().chain(["as run, gated"]);
            for (cfg, (x, y)) in names.zip(all.chain([(gated(&wr), gated(&wl))])) {
                let ratio = (y.run.0 / x.run.0, y.run.1 / x.run.1);
                println!(
                    "| {} | {} | {eta} | {cfg} | {} | {} | {} | {} | {} |",
                    pr.name,
                    pr.label(),
                    f(x.run, 1e9, 2),
                    f(x.m_run, 1.0, 2),
                    f(y.run, 1e9, 2),
                    f(y.m_run, 1.0, 2),
                    f(ratio, 1.0, 2)
                );
                assert!(x.run.0 < y.run.0 && x.run.1 < y.run.1, "{cfg}: cheaper");
                got.push((x.m_run, y.m_run));
            }
        }
    }
    println!("pinned M (register-resident, lifted): {got:?}");
    assert_eq!(
        (reg.retired.clone(), lif.retired.clone()),
        (vec![RETIRED; 2], vec![LIFTED; 2])
    );
    assert_eq!((reg.events.mem_accesses, lif.events.mem_accesses), MEM);
    let at = prices
        .iter()
        .position(|p| p.name == "stage2-10MHz")
        .expect("the 10 MHz pick");
    assert!(
        prices[at].label().starts_with("CALIBRATED"),
        "{}",
        prices[at].label()
    );
    assert_eq!(got.len(), PINNED.len());
    for (x, want) in got.iter().zip(PINNED) {
        assert!(near(x.0, want.0) && near(x.1, want.1), "{got:?}");
    }
}

/// `x` is `want` within one part in 10^4, at both ends.
#[cfg(feature = "opt-in")]
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// The program's instructions by mnemonic (`HALT` included): 1,037
/// (#1042's spilled layout: 1,070, with 18 `EXCH` and 15 more `XORI`
/// moving r29 between frame words).
const MIX: [(&str, usize); 6] = [
    ("ADD", 336),
    ("HALT", 1),
    ("ROTL", 332),
    ("ROTR", 12),
    ("XOR", 332),
    ("XORI", 24),
];
/// The `EXCH`es of one block (#1042: 18).
const EXCH: usize = 0;
/// PISA-T retired per block forward on the core (the `HALT` left out;
/// #1042: 1,069), and per call of the lifted `chacha20::block` under its
/// contract (2,404 with its `HALT`: the scorecard's 4,808 for the two
/// calls).
const RETIRED: u64 = 1_036;
#[cfg(feature = "opt-in")]
const LIFTED: u64 = 2_403;
/// MEM accesses per run on the core: register-resident (#1042: 36),
/// lifted.
#[cfg(feature = "opt-in")]
const MEM: (u64, u64) = (0, 158);
/// M per run by pick, η and configuration: register-resident, lifted.
#[cfg(feature = "opt-in")]
const PINNED: [((f64, f64), (f64, f64)); 24] = [
    (
        (2.553960372929233, 2.778226744344522),
        (1.101808376508693, 1.1985595122012058),
    ),
    (
        (4.804435162391649, 5.279429718085894),
        (2.075431866060074, 2.280919559351015),
    ),
    (
        (6.39229657046863, 6.9536119190013),
        (2.7558964823160634, 2.997895109482042),
    ),
    (
        (2.6344190967741183, 2.846212364454247),
        (1.1372579683698014, 1.2285091895871687),
    ),
    (
        (5.526472068922754, 5.979421531041837),
        (2.384184689246602, 2.5795923849915123),
    ),
    (
        (10.361602114311326, 11.332870815181971),
        (4.4828912027848205, 4.904419185954828),
    ),
    (
        (13.832183469803766, 14.965868754818034),
        (5.963438233340283, 6.452201427378895),
    ),
    (
        (5.699950187694285, 6.120978716685978),
        (2.4606178447772855, 2.64195148893691),
    ),
    (
        (7.3088068616936, 7.882413806867899),
        (3.1531047653891524, 3.400565510557934),
    ),
    (
        (13.675989304309379, 14.91641916926076),
        (5.922256706242808, 6.4616257213658),
    ),
    (
        (18.293181652868245, 19.728860039776507),
        (7.886698373854142, 8.505659176532859),
    ),
    (
        (7.537737506981414, 8.065293488949058),
        (3.253969746267841, 3.481127311444879),
    ),
    (
        (4.361907680508605, 4.680366444337971),
        (1.8817779911086951, 2.0191648265815423),
    ),
    (
        (8.189504875630893, 8.855682365397957),
        (3.538904342879143, 3.8272935183725587),
    ),
    (
        (10.917400208068349, 11.714469295529307),
        (4.706794263653271, 5.050432871480799),
    ),
    (
        (4.491395699964905, 4.792966813272943),
        (1.9388274333071345, 2.068768198523063),
    ),
    (
        (6.260103711441529, 6.664227628821425),
        (2.7006819605303862, 2.875025745201556),
    ),
    (
        (11.731273952016005, 12.576632391288173),
        (5.073034177950943, 5.439529611050282),
    ),
    (
        (15.668386992053945, 16.67986702850768),
        (6.75507653922925, 7.19115365856594),
    ),
    (
        (6.439836600945512, 6.8205889671458735),
        (2.7798665431397915, 2.943906109040831),
    ),
    (
        (7.590572257495387, 8.036208745508016),
        (3.2746616527219925, 3.4669144459033836),
    ),
    (
        (14.205812169035458, 15.138666658148656),
        (6.146195955620767, 6.551037213080096),
    ),
    (
        (18.99841106533353, 20.113792738515716),
        (8.190742348599892, 8.671614347524878),
    ),
    (
        (7.803323737532841, 8.221455724345079),
        (3.368391854165248, 3.5485188321701684),
    ),
];

//! #1056 (#732 Stage 2): ARX-256, a **research-only** in-place reversible
//! ARX block permutation (recant-engine's `arx256`, shared here as
//! `support::arx256_src`; NOT independently analysed, never for
//! production security), beside the `vetted` RFC 8439 ChaCha20 of #1042
//! and #1047. Tier 1: what the backend makes of it (16 words in
//! registers, one register instruction per statement, no temporary, no
//! spill, no `EXCH`, no memory, no erasure, no park); the reference
//! forward and back on R-MIR and PISA-T; two weakened permutations differ
//! and still run back; Baseline A's message as four CTR blocks on the core
//! in lockstep there and back. Tier 2: those four blocks priced at every
//! pick and η against the register-resident ChaCha20 (#1047) and the
//! lifted `chacha20::block` on the same core, and against Baseline A's
//! measured `chacha20` and `aes128` rows.

use crate::support;

use recant_backend::regs::Home;
#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Baseline, Gating, Hold, Prices, Tables};
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Row, Workload};
use recant_emu::encoding::decode;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use support::arx256_reg::{baseline_a_starts, compile, out, program};
use support::arx256_src::{self as arx, Mutant, ROUNDS, STATUS, WORDS};
use support::chacha::{baseline_a, emu};
use support::chacha_reg::on_core;
#[cfg(feature = "opt-in")]
use support::chacha_reg::{self, OnCore, lifted, lifted_keystream, lifted_start};
#[cfg(feature = "opt-in")]
use support::chacha_reg_src::{keystream, start};
use support::cipher::{CHACHA20, CipherStatus};
#[cfg(feature = "opt-in")]
use support::configs::{CONFIGS, f, rows};

/// Statements of `main`: 13 key layers of 8, 12 rounds of 2 quarter
/// rounds of 12.
const STATEMENTS: usize = (ROUNDS + 1) * WORDS + ROUNDS * 24;

/// The program's instructions by mnemonic, sorted.
fn mix(p: &recant_backend::Compiled) -> Vec<(&'static str, usize)> {
    let mut m = std::collections::BTreeMap::new();
    for w in &p.program.machine.prog {
        *m.entry(decode(*w).mnemonic()).or_insert(0) += 1;
    }
    m.into_iter().collect()
}

/// Words for the vectors: a counter-driven generator.
fn vectors() -> Vec<([u32; WORDS], [u32; WORDS])> {
    let mut s = 0x9e37_79b9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let mut v = vec![([0; WORDS], [0; WORDS]), ([u32::MAX; WORDS], [0; WORDS])];
    for _ in 0..6 {
        let x = core::array::from_fn(|_| next());
        let k = core::array::from_fn(|_| next());
        v.push((x, k));
    }
    v
}

/// What the backend makes of ARX-256: 16 variables in r1..r16, each
/// statement one `ADD`, `XOR` or `ROTL`, no temporary (no constant), no
/// frame, no `EXCH`, no data-memory instruction, no branch; no erasure or
/// park can occur (`park::check`).
#[test]
fn arx256_compiles_to_one_register_instruction_per_statement() {
    assert_eq!(
        (STATUS, CHACHA20),
        (CipherStatus::ResearchOnly, CipherStatus::Vetted)
    );
    let (m, p) = program();
    let c = recant_mir::wf::check(m).expect("checked");
    recant_mir::park::check(&c).expect("no SParked possible");
    assert_eq!(m.vars.len(), 2 * WORDS);
    assert_eq!(m.main.blocks.len(), 1);
    assert_eq!(m.main.blocks[0].body.len(), STATEMENTS);
    let l = p.layout;
    let spilled = (0..2 * WORDS)
        .filter(|&i| matches!(l.home(i), Home::Word(_)))
        .count();
    println!(
        "layout: {} variables, {} in registers, {spilled} spilled, scratch {}; {} PISA-T {:?}",
        l.vars(),
        l.resident_vars(),
        l.is_scratch(),
        p.program.machine.prog.len(),
        mix(p)
    );
    assert!(!l.is_spilled() && !l.is_scratch());
    assert_eq!((l.resident_vars(), spilled, l.frame()), (2 * WORDS, 0, 0));
    assert!(!p.uses_memory() && recant_backend::scratch::plain(&p.program));
    assert_eq!(mix(p), MIX);
    assert_eq!(p.program.machine.prog.len(), STATEMENTS + 1);
}

/// The reference forward on PISA-T and R-MIR, and back from there to the
/// start; the key unchanged.
#[test]
fn arx256_runs_forward_and_back_on_pisa_t_and_r_mir() {
    let (m, p) = program();
    let c = recant_mir::wf::check(m).expect("checked");
    let mut starts: Vec<Vec<u32>> = vectors().iter().map(|(x, k)| arx::store(x, k)).collect();
    starts.extend(baseline_a_starts());
    for s in &starts {
        let k: [u32; WORDS] = s[..WORDS].try_into().expect("key");
        let end = emu(p, s, EmuDir::Forward);
        assert_eq!(out(&end), arx::encrypt_block(arx::block(s), &k));
        assert_eq!(end[..WORDS], s[..WORDS], "the key unchanged");
        assert_eq!(arx::decrypt_block(out(&end), &k), arx::block(s));
        assert_eq!(emu(p, &end, EmuDir::Backward), *s);
        assert_eq!(interp::run(&c, Dir::Forward, 1, 1, s), Ok(end.clone()));
        assert_eq!(interp::run(&c, Dir::Backward, 1, 1, &end), Ok(s.clone()));
    }
}

/// The two weakened permutations of the differential proofs give other
/// blocks, and still run back to their start.
#[test]
fn weakened_arx256_differs_and_still_runs_back() {
    let s = &baseline_a_starts()[0];
    let want = out(&emu(&program().1, s, EmuDir::Forward));
    for mutant in [Mutant::LaneRotZero, Mutant::ColumnsOnly] {
        let (_, p) = compile(ROUNDS, mutant);
        let end = emu(&p, s, EmuDir::Forward);
        let k: [u32; WORDS] = s[..WORDS].try_into().expect("key");
        assert_eq!(
            out(&end),
            arx::run(&arx::steps(ROUNDS, mutant), arx::block(s), &k)
        );
        assert_ne!(out(&end), want, "{mutant:?}");
        assert_eq!(emu(&p, &end, EmuDir::Backward), *s, "{mutant:?} back");
    }
}

/// Baseline A's message as four CTR blocks on the core, a thread each, in
/// lockstep with the emulator there and back: the reference's blocks, no
/// MEM access, back in as many instructions.
#[test]
fn baseline_a_blocks_run_on_the_core_in_lockstep_there_and_back() {
    let (key, counter, nonce, data) = baseline_a();
    let r = on_core(&program().1, &baseline_a_starts(), out);
    let k: [u32; WORDS] = arx::words(&key);
    for (j, b) in r.keystream.iter().enumerate() {
        assert_eq!(
            *b,
            arx::encrypt_block(arx::ctr_block(counter + j as u32, &nonce), &k)
        );
    }
    let stream: Vec<u8> = r
        .keystream
        .iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let ct: Vec<u8> = data.iter().zip(&stream).map(|(d, s)| d ^ s).collect();
    assert_eq!(ct, arx::encrypt(&key, counter, &nonce, data));
    assert_eq!(r.back, r.retired);
    assert_eq!((r.retired.clone(), r.mem), (vec![RETIRED; 4], 0));
}

/// A run's workload: the message's bytes.
#[cfg(feature = "opt-in")]
fn work<'a, const N: usize>(r: &'a OnCore<N>, bytes: usize, how: &'static str) -> Workload<'a> {
    Workload {
        name: "chacha20",
        how,
        runs: 1.0,
        units: (bytes as f64, "byte"),
        events: &r.events,
        bits: r.bits,
    }
}

/// `w`'s rows at `p` and `eta` against `b`: [`CONFIGS`], then as run with
/// idle datapath stages gated.
#[cfg(feature = "opt-in")]
fn all_rows(w: &Workload, b: &Baseline, p: &Prices, eta: f64) -> Vec<Row> {
    let mut r = rows(w, b, p, eta).to_vec();
    r.push(w.row(b, p, eta, Gating::Ideal, Hold::All));
    r
}

/// Baseline A's message on the core: ARX-256 (four blocks), the
/// register-resident ChaCha20 (two blocks, #1047) and the lifted
/// `chacha20::block` (two calls under its entry contract), at every pick,
/// η and configuration (as run, idle stopped, a full barrel, as run
/// gated): core energy, and M against Baseline A's `chacha20` row (the
/// same message, whole run; the row also runs `encrypt`'s harness [I])
/// and its `aes128` row (one AES-128 block).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn research_only_arx256_against_chacha20_and_baseline_a() {
    let (key, counter, nonce, data) = baseline_a();
    let arx = on_core(&program().1, &baseline_a_starts(), out);
    let cs: Vec<Vec<u32>> = (0..2).map(|j| start(&key, counter + j, &nonce)).collect();
    let reg = on_core(&chacha_reg::program().1, &cs, keystream);
    let ls: Vec<Vec<u32>> = (0..2)
        .map(|j| lifted_start(&key, counter + j, &nonce))
        .collect();
    let lif = on_core(&lifted().compiled, &ls, lifted_keystream);
    assert_eq!(reg.keystream, lif.keystream);
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = Baseline::of(&t, "chacha20").expect("Baseline A's chacha20 row");
    let ta = Baseline::of(&t, "aes128").expect("Baseline A's aes128 row");
    let n = data.len();
    let (wa, wr, wl) = (
        work(
            &arx,
            n,
            "ARX-256, four CTR blocks, a thread each (research-only)",
        ),
        work(
            &reg,
            n,
            "register-resident ChaCha20, two blocks, a thread each",
        ),
        work(&lif, n, "lifted chacha20::block, two calls"),
    );
    let sum = |v: &[u64]| v.iter().sum::<u64>();
    println!(
        "{} — PISA-T per run: ARX-256 {} ({:?}), register-resident ChaCha20 {}, lifted {}; cycles {}, {}, {}; MEM {}, {}, {}; Baseline A chacha20 {:.3} nJ, aes128 {:.3} nJ",
        STATUS.warning().expect("research-only"),
        sum(&arx.retired),
        arx.retired,
        sum(&reg.retired),
        sum(&lif.retired),
        arx.events.cycles,
        reg.events.cycles,
        lif.events.cycles,
        arx.events.mem_accesses,
        reg.events.mem_accesses,
        lif.events.mem_accesses,
        tb.energy * 1e9,
        ta.energy * 1e9
    );
    println!(
        "\n| pick | label | η | configuration | ARX-256 core nJ | M chacha20 | M aes128 | register-resident ChaCha20 nJ | M chacha20 | lifted block nJ | ChaCha20 reg / ARX-256 |\n|---|---|---|---|---|---|---|---|---|---|---|"
    );
    let mut got = Vec::new();
    for pr in &prices {
        for &eta in pr.etas() {
            let a = all_rows(&wa, &tb, pr, eta);
            let s = all_rows(&wa, &ta, pr, eta);
            let r = all_rows(&wr, &tb, pr, eta);
            let l = all_rows(&wl, &tb, pr, eta);
            let names = CONFIGS.iter().copied().chain(["as run, gated"]);
            for (i, cfg) in names.enumerate() {
                let ratio = (r[i].run.0 / a[i].run.0, r[i].run.1 / a[i].run.1);
                println!(
                    "| {} | {} | {eta} | {cfg} | {} | {} | {} | {} | {} | {} | {} |",
                    pr.name,
                    pr.label(),
                    f(a[i].run, 1e9, 2),
                    f(a[i].m_run, 1.0, 2),
                    f(s[i].m_run, 1.0, 1),
                    f(r[i].run, 1e9, 2),
                    f(r[i].m_run, 1.0, 2),
                    f(l[i].run, 1e9, 2),
                    f(ratio, 1.0, 3)
                );
                assert!(a[i].run.0 < r[i].run.0 && a[i].run.1 < r[i].run.1, "{cfg}");
                assert!(r[i].run.0 < l[i].run.0 && r[i].run.1 < l[i].run.1, "{cfg}");
                got.push((a[i].m_run, s[i].m_run, r[i].m_run));
            }
        }
    }
    println!("pinned M (ARX-256 chacha20, ARX-256 aes128, register-resident chacha20): {got:?}");
    let at = prices
        .iter()
        .position(|p| p.name == "stage2-10MHz")
        .expect("10 MHz");
    assert!(prices[at].label().starts_with("CALIBRATED"));
    assert_eq!(
        (
            sum(&arx.retired),
            arx.events.mem_accesses,
            arx.events.cycles
        ),
        (4 * RETIRED, 0, CYCLES)
    );
    assert_eq!(got.len(), PINNED.len());
    let near = |x: (f64, f64), w: (f64, f64)| {
        ((x.0 - w.0) / w.0).abs() < 1e-4 && ((x.1 - w.1) / w.1).abs() < 1e-4
    };
    for (x, w) in got.iter().zip(PINNED) {
        assert!(
            near(x.0, w.0) && near(x.1, w.1) && near(x.2, w.2),
            "{got:?}"
        );
    }
}

/// The program's instructions by mnemonic (`HALT` included): the 104 key
/// XORs and 96 round XORs, 96 additions, 96 rotations.
const MIX: [(&str, usize); 4] = [("ADD", 96), ("HALT", 1), ("ROTL", 96), ("XOR", 200)];
/// PISA-T retired per block forward on the core (the `HALT` left out).
const RETIRED: u64 = STATEMENTS as u64;
/// Core cycles of the four-block run.
#[cfg(feature = "opt-in")]
const CYCLES: u64 = 1_966;
/// A figure's low and high end.
#[cfg(feature = "opt-in")]
type Range = (f64, f64);
/// M per run by pick, η and configuration: ARX-256 against `chacha20`,
/// against `aes128`; the register-resident ChaCha20 against `chacha20`.
#[cfg(feature = "opt-in")]
const PINNED: [(Range, Range, Range); 24] = [
    (
        (6.736947351989319, 7.328526905478481),
        (381.5902796806372, 415.09818696784754),
        (2.553960372929233, 2.778226744344522),
    ),
    (
        (7.977101617926657, 8.695324327633134),
        (451.83438112020474, 492.51553689455585),
        (4.804435162391649, 5.279429718085894),
    ),
    (
        (8.446963325262118, 9.188701464394574),
        (478.44801648732954, 520.4611196293293),
        (6.39229657046863, 6.9536119190013),
    ),
    (
        (6.807037973367632, 7.38802341505993),
        (385.5603121623134, 418.4681538898101),
        (2.6344190967741183, 2.846212364454247),
    ),
    (
        (14.577967522600916, 15.772777243124601),
        (825.7168140822587, 893.3925359780441),
        (5.526472068922754, 5.979421531041837),
    ),
    (
        (17.233412688564183, 18.685508110138557),
        (976.1250050053046, 1058.3737549347395),
        (10.361602114311326, 11.332870815181971),
    ),
    (
        (18.27824244224069, 19.776326568866686),
        (1035.3056482689544, 1120.159263860226),
        (13.832183469803766, 14.965868754818034),
    ),
    (
        (14.72910193932169, 15.896723131140353),
        (834.277282397158, 900.4130073580423),
        (5.699950187694285, 6.120978716685978),
    ),
    (
        (19.279487479523404, 20.792572737750216),
        (1092.0175912074342, 1177.7208922280258),
        (7.3088068616936, 7.882413806867899),
    ),
    (
        (22.769108629743776, 24.60966903293476),
        (1289.6746962906223, 1393.9266552754827),
        (13.675989304309379, 14.91641916926076),
    ),
    (
        (24.17313289843304, 26.070279338276098),
        (1369.2006277511578, 1476.657700331823),
        (18.293181652868245, 19.728860039776507),
    ),
    (
        (19.478941009979952, 20.952749594889983),
        (1103.3149228464783, 1186.7935372289223),
        (7.537737506981414, 8.065293488949058),
    ),
    (
        (11.506029110436229, 12.346073438624984),
        (651.7178533343352, 699.2991588410536),
        (4.361907680508605, 4.680366444337971),
    ),
    (
        (13.615740387731824, 14.632442143341226),
        (771.2149006299331, 828.8023340778473),
        (8.189504875630893, 8.855682365397957),
    ),
    (
        (14.426564560661749, 15.479834426235154),
        (817.1411349842493, 876.7998381897394),
        (10.917400208068349, 11.714469295529307),
    ),
    (
        (11.618964264381285, 12.444640362888896),
        (658.1146610764864, 704.8821296187633),
        (4.491395699964905, 4.792966813272943),
    ),
    (
        (16.51317286242918, 17.579188445100666),
        (935.3295968875859, 995.7102356371842),
        (6.260103711441529, 6.664227628821425),
    ),
    (
        (19.524741028946433, 20.81388394493424),
        (1105.909101060093, 1178.927989312922),
        (11.731273952016005, 12.576632391288173),
    ),
    (
        (20.704654239499856, 22.041252859099433),
        (1172.7410634445116, 1248.4479102440714),
        (15.668386992053945, 16.67986702850768),
    ),
    (
        (16.670029368140913, 17.716115563340054),
        (944.2141724612088, 1003.465982359682),
        (6.439836600945512, 6.8205889671458735),
    ),
    (
        (20.022740451358636, 21.198259691863974),
        (1134.116496628199, 1200.699578299744),
        (7.590572257495387, 8.036208745508016),
    ),
    (
        (23.660580481907854, 25.081578582592805),
        (1340.1689298984086, 1420.6562833443145),
        (14.205812169035458, 15.138666658148656),
    ),
    (
        (25.105043193476455, 26.5789404044672),
        (1421.9853522774486, 1505.4689865671533),
        (18.99841106533353, 20.113792738515716),
    ),
    (
        (20.208495406558278, 21.360525797458152),
        (1144.637921481811, 1209.8905613045445),
        (7.803323737532841, 8.221455724345079),
    ),
];

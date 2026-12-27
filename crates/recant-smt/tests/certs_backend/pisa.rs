//! The PISA-T encoding against the recant-emu emulator, on the backend's
//! real programs: for concrete start stores, the solver's values of the
//! encoded run (why and where it stops, BR, every register and every data
//! word it changed) are the emulator's, forward from index 0 and backward
//! from `main_halt`. The decoder read from the spec against the emulator's
//! decoder on every program word. Needs Z3 for the runs
//! (scripts/smt/setup.sh).

use crate::support::{Built, LIMIT, built, solved, words};
use recant_backend::regs::Home;
use recant_emu::encoding;
use recant_emu::machine::{Dir as EmuDir, Res};
use recant_emu::step::run as emu_run;
use recant_mir::ir::Dir;
use recant_smt::backend_cert::{image, load};
use recant_smt::model::{Response, Val as Got, responses};
use recant_smt::pisa::{self, Why};
use recant_smt::pisa_decode::decode;
use recant_smt::pisa_word::{Val, Words};
use recant_smt::smtlib::{Script, Sort, eq, lit};
use std::collections::BTreeMap;

/// The emulator's decoding of `w` (`Add { d: Reg(1), s: Reg(2) }`) as the
/// spec's constructor (`IAdd`) and each field's bits.
fn emu_decoded(w: u32) -> (String, Vec<(String, u32)>) {
    let debug = format!("{:?}", encoding::decode(w));
    let (head, rest) = debug.split_once(" { ").unwrap_or((debug.as_str(), ""));
    let fields = rest
        .trim_end_matches(" }")
        .split(", ")
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once(": ").expect("a field");
            let digits = v.rsplit('(').next().unwrap_or(v).trim_end_matches(')');
            (k.to_string(), digits.parse().expect("a number"))
        })
        .collect();
    (format!("I{head}"), fields)
}

#[test]
fn the_spec_decoder_agrees_with_the_emulator_on_every_program_word() {
    let (all, _) = built();
    let mut seen = std::collections::BTreeSet::new();
    let mut ws: Vec<u32> = all
        .iter()
        .flat_map(|b| b.compiled.program.machine.prog.iter().copied())
        .collect();
    // every opcode, with field bits from the words: as they are (reserved
    // bits mostly set) and as the emulator's canonical encoding of them
    for (k, r) in (0..64u32).flat_map(|k| {
        words(64, 29 + u64::from(k))
            .into_iter()
            .map(move |r| (k, r))
    }) {
        let raw = (k << 26) | (r & 0x03ff_ffff);
        ws.push(raw);
        ws.push(encoding::encode(encoding::decode_raw(raw)));
    }
    for w in &ws {
        let mine = decode(*w).expect("the spec's encoding reads");
        let fields: Vec<(String, u32)> = mine
            .fields
            .iter()
            .map(|(n, v)| (n.to_string(), *v))
            .collect();
        assert_eq!(
            (mine.name.to_string(), fields),
            emu_decoded(*w),
            "word {w:#010x}"
        );
        seen.insert(mine.name);
    }
    println!("decoder: {} words, constructors {seen:?}", ws.len());
    assert_eq!(seen.len(), 34, "every constructor of the spec: {seen:?}");
}

/// A register other than the variables set to a constant at the start.
type Dirty = Option<(usize, u32)>;

/// Compare the encoded runs of `b` with the emulator on `starts`, in
/// direction `dir`, with the start machine `dirty`; gives how each run
/// compared stops.
fn agree(b: &Built, dir: Dir, dirty: Dirty, starts: &[Vec<u32>]) -> Vec<String> {
    let mut seen = Vec::new();
    let p = &b.compiled;
    let emu_dir = match dir {
        Dir::Forward => EmuDir::Forward,
        Dir::Backward => EmuDir::Backward,
    };
    let mut s = Script::new();
    let x: Vec<String> = (0..p.layout.vars())
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut w = Words::new(&mut s);
    let pc0 = p.load(&vec![0; p.layout.vars()], emu_dir).pc;
    let store: Vec<Val> = x.iter().map(|n| Val::T(n.clone())).collect();
    let mut start = load(p, &store, pc0);
    let at = |st: &[u32]| {
        let mut m = p.load(st, emu_dir);
        if let Some((r, v)) = dirty {
            m.regs[r] = v;
        }
        m
    };
    if let Some((r, v)) = dirty {
        start.regs[r] = Val::C(v);
    }
    let img = image(p).expect("an image");
    let stops = pisa::run(&mut w, img, dir, vec![("true".to_string(), start)])
        .unwrap_or_else(|e| panic!("{} {dir:?}: {e}", b.name));
    let m = recant_smt::pisa_merge::merged(&mut w, &stops.iter().collect::<Vec<_>>());
    let mut shown = vec![w.s.define("o", Sort::Bool, &m.any)];
    shown.push(w.s.define("o", Sort::Bv(8), &m.why));
    for t in [&m.pc, &m.br]
        .into_iter()
        .chain(&m.regs)
        .chain(m.mem.values())
    {
        shown.push(w.s.define("o", Sort::Bv(32), t));
    }
    let mut q = s.text().to_string();
    for st in starts {
        q.push_str("(push 1)\n");
        for (xi, v) in x.iter().zip(st) {
            q.push_str(&format!("(assert {})\n", eq(xi, &lit(32, u64::from(*v)))));
        }
        q.push_str(&format!(
            "(check-sat)\n(get-value ({}))\n(pop 1)\n",
            shown.join(" ")
        ));
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{}: {e}", b.name));
    let rs = responses(&ans.stdout).unwrap_or_else(|e| panic!("{}: {e}", b.name));
    assert_eq!(rs.len(), 2 * starts.len(), "{}: {}", b.name, ans.stdout);
    let word = |g: &Got| match g {
        Got::Bv(v) => *v as u32,
        Got::Bool(_) => panic!("a word"),
    };
    for (st, pair) in starts.iter().zip(rs.chunks(2)) {
        let [Response::Status(sat), Response::Values(vals)] = pair else {
            panic!("{}: {pair:?}", b.name);
        };
        let what = format!("{} {dir:?} from {st:x?}, {dirty:x?}", b.name);
        assert_eq!(sat, "sat", "{what}");
        let v: Vec<Got> = vals.iter().map(|(_, v)| *v).collect();
        assert_eq!(v[0], Got::Bool(true), "{what}: no path is taken");
        let Res::Stop(trap, end) = emu_run(LIMIT, Res::Run(at(st))) else {
            panic!("{what}: the emulator does not stop");
        };
        let why = Why::ALL[word(&v[1]) as usize];
        assert_eq!(why.name(), trap.to_string(), "{what}: the stop");
        assert_eq!(
            (word(&v[2]), word(&v[3])),
            (end.pc, end.br),
            "{what}: PC, BR"
        );
        let regs: Vec<u32> = v[4..36].iter().map(word).collect();
        let mut emu_regs = end.regs.clone();
        emu_regs[0] = 0;
        assert_eq!(regs, emu_regs, "{what}: the registers");
        let mut mem = vec![0; end.mem.len()];
        for (k, got) in m.mem.keys().zip(&v[36..]) {
            mem[*k as usize] = word(got);
        }
        assert_eq!(mem, end.mem, "{what}: the data memory");
        seen.push(format!("{dir:?} {trap}"));
    }
    seen
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pisa_encoding_agrees_with_the_emulator() {
    let (all, _) = built();
    // every run, then each run's solver query at once (#222)
    let mut runs: Vec<(&Built, Dir, Dirty, Vec<Vec<u32>>)> = Vec::new();
    for b in &all {
        let l = b.compiled.layout;
        let others: Vec<usize> = (1..32)
            .filter(|r| {
                (0..l.vars()).all(|i| !matches!(l.home(i), Home::Reg(h) if h.index() == *r))
            })
            .collect();
        let consts = words(b.starts.len(), 19);
        for dir in [Dir::Forward, Dir::Backward] {
            runs.push((b, dir, None, b.starts.clone()));
            // each start again with one other register set, in turn the
            // condition register (the first after the variables), the link
            // r31, the stack pointer r30 and a temporary; to a large word
            // or a small one
            let n = others.len();
            for (j, st) in b.starts.iter().enumerate() {
                let r = [
                    others[0],
                    others[n - 1],
                    others[n - 2],
                    others[1 + j % (n - 3)],
                ][j % 4];
                let v = match j % 8 < 4 {
                    true => consts[j] | 1,
                    false => j as u32 - 2,
                };
                runs.push((b, dir, Some((r, v)), vec![st.clone()]));
            }
        }
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let stops = recant_smt::cert_par::each(&runs, |(b, dir, dirty, starts)| {
        agree(b, *dir, *dirty, starts)
    });
    for k in stops.into_iter().flatten() {
        *seen.entry(k).or_default() += 1;
    }
    let runs: usize = seen.values().sum();
    println!(
        "pisa encoder: {} programs, {runs} runs agree with recant-emu: {seen:?}",
        all.len()
    );
    assert!(all.len() >= 20, "{} programs", all.len());
    // both directions finish, and false assertions stop both ways
    for k in [
        "Forward THalt",
        "Backward TPc",
        "Forward TCome",
        "Backward TCome",
    ] {
        assert!(seen.contains_key(k), "no run ends with {k}: {seen:?}");
    }
}

//! The front end (#410): ID, the register file's ports and the control
//! logic, priced [I] from the #20 slice (PR #294), since no simulation of
//! any of them exists.
//!
//! **The unit.** A logic stage (SE) is one 2LAL latch-pair gate stage of
//! one bit per cycle (a 2-input AND, OR, XOR or MUX: one tick, one level)
//! with its share of the Bennett copy stages, priced as the #20 prefix
//! slice per stage ([`crate::energy::Prices::stage`], [SIM]); what it
//! stands for is [I]. A 32-bit adder pass is exactly W·L·stages SE (504),
//! so the SE and the pass come from one source. Control state is priced as
//! held bits (the #20 `rf` row, [SIM]).
//!
//! **The counts.** The ISA's facts ([`Isa`]) are exact: derived from
//! `recant_emu`'s encoding and from [`crate::decode`] on probe words, never
//! typed. The gate structures built on them are [I] ([`ASSUMPTIONS`]):
//! an n-input AND or OR is n − 1 SE ([`tree`]), an n-bit equality 2n − 1
//! ([`equality`]), a compare with a constant 2(n − 1) ([`constant`]), a
//! decoder its two predecoded halves and one AND2 per line ([`decoder`]).
//!
//! **The blocks**, each its own ledger line ([`Lines`]) so a later SPICE
//! run can replace one:
//! - **ID** ([`IdParts`]): the opcode decode and the canonical check, the
//!   port enables and field selects, the immediates, every trap check in
//!   `decode.rs`'s order, BGTZ's resolve and the next BR, Δ and PC; and
//!   the PC add, one adder pass ([`Lines::pc_add`]).
//! - **The register file's ports** (#2 §6 invariant 3): 3 reads in ID, 2
//!   writes and 2 uncomputes in WB (exact: the most any opcode has), each
//!   an index decoder of the `nregs − 1` stored rows and the barrel's
//!   thread select, one AND2 per row of each of the N contexts (the
//!   largest [I] count; [`Front::without_thread_select`] drops it). Each
//!   operand read or uncompute pulses its row's 32 + 2 read stages
//!   ([`READ_SE`]). The `rf` row's hold has one read stage and one
//!   bit-line sense stage per stored bit: the 4 further read-type ports'
//!   read stages per stored bit (9 with dual issue) and their gate load on
//!   the ring nodes are not in it (bounded above by [`read_gates`], a
//!   sensitivity), and its sense stage per stored bit overcounts an
//!   array's one per column per port (not taken off). The ports' data
//!   latches are the stage latches' operand copies and results; the write
//!   port's switches are ideal in the decks (no figure).
//! - **Control**: each later stage kind re-decodes its controls from the
//!   carried opcode (invariant 4), and held bits: the thread ring, a valid
//!   bit per stage latch, a direction bit per later latch and a stop code
//!   per context.
//! - **The second lane** (dual issue, #404): the same functions, its ID
//!   without the resolve (a bundle holds no branch or come-from) and
//!   without the BR checks (neither member writes BR, so the second
//!   member's BR = 0 test, PARK's and WAKE's among them, is the first
//!   lane's result), its own ports, re-decodes and control bits, and the
//!   bundle check as logic. Less #404's proxy ([`Lines::lane2_added`]),
//!   it is the one second-lane line of the restated core and of #413's
//!   core figure ([`crate::energy::Ledger::core_lane2`]), which leaves out
//!   [`Lines::lane1`]: the first lane's front end and the read pulses of
//!   both lanes' operands (in `rf_ports`, the same count single and dual).

use recant_emu::encoding::{decode_raw, encode};
use recant_emu::isa::{Instr, OFF16_BITS, Off26, Reg};
use recant_emu::machine::{LIVE, Machine, NULL_ZERO, PEAK, Trap};
use recant_spice::tank_schema::WORD_BITS;

use crate::decode::decode;
use crate::energy::{Gating, Prices};
use crate::events::{BUNDLE_COMPARES, BUNDLE_FLAGS, Bits, Events, PARK_FLAG_BITS};
use crate::timing::Timing;
use crate::uop::{Fetched, Stage};

/// The read stages one operand read pulses: the word and its park flags.
pub const READ_SE: u64 = WORD_BITS + PARK_FLAG_BITS;

/// The ring nodes each read port's gates load: S_0 (the forward gate) and
/// S_2 (the reverse).
pub const READ_GATE_NODES: u64 = 2;

/// The stage kinds after ID, each re-decoding its controls from the
/// carried opcode (#2 §6 invariant 4). [I]
pub const LATER_STAGES: [Stage; 3] = [Stage::Ex(0), Stage::Mem(0), Stage::Wb];

/// Every [I] structure of the front end: name and what it assumes.
pub const ASSUMPTIONS: [(&str, &str); 14] = [
    (
        "se-slice",
        "a logic stage (SE) priced as the #20 prefix slice per stage with its copies' share (PR #294): its And/Xor/Mux/Buf stages, its 14:9 copy ratio and its median/p90 stage wire stand for every decode, compare and mux stage",
    ),
    (
        "gate-trees",
        "n-input AND/OR = n - 1 SE, n-bit equality = 2n - 1, compare with a constant = 2(n - 1), decoder = two predecoded halves + one AND2 per line",
    ),
    (
        "thread-select",
        "each port's row enable is index line AND thread line for every stored row of every one of the N contexts: (nregs - 1) x N SE per port, the largest [I] count",
    ),
    (
        "ports",
        "3 reads in ID, 2 writes and 2 uncomputes in WB, each its own decoder (ID and WB serve different threads; WB un-decodes from the carried word)",
    ),
    (
        "reads",
        "an operand read or uncompute pulses 32 + 2 read stages at the SE price, about 6 fJ a read: an overprice against Recant (PR #294 measured a read 0.9 aJ above hold per 4-bit row at 10 MHz), about 2% of the added energy",
    ),
    (
        "read-stages-at-rest",
        "the rf row's hold has one read stage per stored bit (its ring node S_0 gating the forward gate, S_2 the reverse) and one bit-line sense stage per stored bit; the design has 5 read-type ports per lane (3 reads, 2 uncomputes), so each ring node drives 5 read gates (10 with dual issue): the 4 (9) further read stages and their gate load on S_0 and S_2 are not in the hold (against Baseline A's favour: left out, bounded by the `read gates` sensitivity), while the hold's one sense stage per stored bit overcounts an array's one per column per port (in Baseline A's favour: not taken off, no figure for its share)",
    ),
    (
        "read-gates",
        "the sensitivity's upper side: each further read-type port's two gates (on S_0 and S_2) priced as two of the ring's stages' share of the held bit's energy, per stored bit read (31 x (32 + 2) of each context's bits), on the contexts' hold as each configuration holds them",
    ),
    (
        "stopped-front",
        "with idle contexts stopped the front end stays clocked: its shared parts (ID, the decoders, the re-decodes, the PC add) serve the whole barrel, as EX does; its per-context share (the thread-select rows, 31 per port per context, and the stop codes) is kept clocked too, against Recant, and the `context share stopped` sensitivity stops it with the released contexts",
    ),
    (
        "still-out",
        "not priced: IF/IMEM; EX's result select and its non-adder units (the shifter, the MAC multiply: every pass priced as an adder pass, `adder-per-step`); MEM's sequencer (inside the memory class); WB un-fetch beyond the carried word; word and bit lines beyond the slice's stage wire",
    ),
    (
        "write-switches",
        "the write port's link-swap switches and the gated-clock cells are ideal in the decks: left out (no figure)",
    ),
    (
        "redecode",
        "EX, MEM and WB each decode their controls from the carried opcode with the opcode decoder",
    ),
    (
        "control-bits",
        "held: the thread ring (N), a valid bit per stage latch, a direction bit per later latch, a stop code per context",
    ),
    (
        "tmem",
        "the address check as an OR of the bits above a power-of-two bank, 31 at most",
    ),
    (
        "lane2",
        "the second lane's ID is the first's without the resolve (a bundle holds no branch or come-from) and the BR checks (neither member writes BR, so the second member's BR = 0 test is the first lane's result); its operand reads' pulses are in the ports line with the first lane's; the bundle check is 12 index equalities and 12 class flags as logic",
    ),
];

/// The ISA's facts the counts use, all derived (exact).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Isa {
    /// Legal opcodes.
    pub legal: u64,
    /// Opcode bits.
    pub opcode_bits: u64,
    /// Field bits below the opcode.
    pub field_bits: u64,
    /// A register field's bits.
    pub reg_bits: u64,
    /// The opcodes of each format (opcodes with one used-bit mask).
    pub formats: Vec<u64>,
    /// For each field bit, the formats that reserve it (must be 0).
    pub reserving: Vec<u64>,
    /// The most operands any opcode reads in ID.
    pub reads: u64,
    /// The most registers any opcode writes in WB.
    pub writes: u64,
    /// The most read-only operands any opcode uncomputes in WB.
    pub uncomputes: u64,
    /// The register-field pairs some opcode traps `TAlias` on.
    pub alias_pairs: u64,
    /// Per port (reads, then writes, then uncomputes): the opcodes using it.
    pub users: Vec<u64>,
    /// Per port: the distinct fields it takes its index from.
    pub fields: Vec<u64>,
    /// Trap kinds.
    pub traps: u64,
}

/// The register fields F1, F2, F3: their low bits.
const FIELDS: [u32; 3] = [21, 16, 11];

/// The canonical word of opcode `op` whose fields F1, F2, F3 name r1, r2,
/// r3 (or `regs`), so a register's index is its field's number.
fn probe(op: u32, regs: [u32; 3]) -> u32 {
    let f = FIELDS.iter().zip(regs).map(|(s, r)| r << s).sum::<u32>();
    encode(decode_raw((op << 26) | f))
}

/// The probe machines: every flag live, peak-parked or NullZero; one input
/// word; one data word.
fn machines() -> [Machine; 3] {
    [LIVE, PEAK, NULL_ZERO].map(|flag| {
        let mut m = Machine::new(Vec::new(), 32, 1);
        m.park.iter_mut().for_each(|f| *f = flag);
        m.input.push_back(0);
        m
    })
}

/// The first decode of `word` that does not trap on a probe machine.
fn decoded(ms: &[Machine], word: u32) -> Option<crate::uop::Uop> {
    let f = Fetched {
        thread: 0,
        word,
        pc: 0,
    };
    ms.iter().find_map(|m| decode(m, f).ok().map(|(u, _)| u))
}

/// The bits a count up to `n` needs.
fn bits_for(n: u64) -> u64 {
    u64::from(u64::BITS - n.saturating_sub(1).leading_zeros())
}

impl Isa {
    /// The facts, derived once.
    pub fn get() -> &'static Isa {
        static ISA: recant_meter::Once<Isa> = recant_meter::Once::new();
        ISA.get_or_init(Isa::derive)
    }

    fn derive() -> Isa {
        let ms = machines();
        let all = Off26::from_bits(u32::MAX);
        let field_bits =
            u64::from((encode(Instr::Bra { off: all }) & !(u32::MAX << 26)).count_ones());
        let opcode_bits = WORD_BITS - field_bits;
        let ops: Vec<u32> = (0..1u32 << opcode_bits)
            .filter(|&k| decode_raw(k << 26) != Instr::Illegal)
            .collect();
        let field_mask = (1u32 << field_bits) - 1;
        let mut masks: Vec<(u32, u64)> = Vec::new();
        for &k in &ops {
            let used = encode(decode_raw((k << 26) | field_mask)) & field_mask;
            match masks.iter_mut().find(|(m, _)| *m == used) {
                Some((_, n)) => *n += 1,
                None => masks.push((used, 1)),
            }
        }
        let reserving = (0..field_bits)
            .map(|j| masks.iter().filter(|(m, _)| m & (1 << j) == 0).count() as u64)
            .collect();
        let reg_bits = bits_for(Reg::from_bits(u32::MAX).index() as u64 + 1);
        let mut ports: [Vec<Vec<usize>>; 3] = Default::default();
        for &k in &ops {
            let i = decode_raw(probe(k, [1, 2, 3]));
            let field = |r: &Reg| r.index();
            let read: Vec<usize> = i.operands().iter().map(field).collect();
            let (w, u) = decoded(&ms, probe(k, [1, 2, 3]))
                .map(|u| {
                    (
                        u.writes.iter().map(field).collect(),
                        u.reads.iter().map(field).collect(),
                    )
                })
                .unwrap_or((Vec::new(), Vec::new()));
            for (kind, regs) in [read, w, u].into_iter().enumerate() {
                ports[kind].push(regs);
            }
        }
        let most = |kind: usize| ports[kind].iter().map(Vec::len).max().unwrap_or(0);
        let mut users = Vec::new();
        let mut fields = Vec::new();
        for (kind, per_op) in ports.iter().enumerate() {
            for p in 0..most(kind) {
                let taken: Vec<usize> = per_op.iter().filter_map(|r| r.get(p).copied()).collect();
                let mut distinct = taken.clone();
                distinct.sort_unstable();
                distinct.dedup();
                users.push(taken.len() as u64);
                fields.push(distinct.len() as u64);
            }
        }
        let pairs = [(0, 1), (0, 2), (1, 2)];
        let alias_pairs = pairs
            .iter()
            .filter(|(x, y)| {
                ops.iter().any(|&k| {
                    let mut regs = [1, 2, 3];
                    regs[*y] = regs[*x];
                    let f = Fetched {
                        thread: 0,
                        word: probe(k, regs),
                        pc: 0,
                    };
                    matches!(decode(&ms[0], f), Err(Trap::TAlias))
                })
            })
            .count() as u64;
        Isa {
            legal: ops.len() as u64,
            opcode_bits,
            field_bits,
            reg_bits,
            formats: masks.iter().map(|(_, n)| *n).collect(),
            reserving,
            reads: most(0) as u64,
            writes: most(1) as u64,
            uncomputes: most(2) as u64,
            alias_pairs,
            users,
            fields,
            traps: Trap::ALL.len() as u64,
        }
    }

    /// The ports one lane uses each cycle: reads, writes and uncomputes.
    pub fn ports(&self) -> u64 {
        self.reads + self.writes + self.uncomputes
    }
}

/// An n-input AND or OR of 2-input stages. [I]
pub fn tree(n: u64) -> u64 {
    n.saturating_sub(1)
}

/// An n-bit equality: n XOR and an n-input OR. [I]
pub fn equality(n: u64) -> u64 {
    n + tree(n)
}

/// An n-bit compare with a constant. [I]
pub fn constant(n: u64) -> u64 {
    2 * tree(n)
}

/// A decoder of `n` bits to `lines` lines: its two halves predecoded, then
/// one AND2 per line. [I]
pub fn decoder(n: u64, lines: u64) -> u64 {
    let (a, b) = (n / 2, n - n / 2);
    (1 << a) * tree(a) + (1 << b) * tree(b) + lines
}

/// The ID stage's logic, in SE, by part. [I] structures on exact facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdParts {
    /// The opcode decode and the illegal-opcode test.
    pub opcode: u64,
    /// The canonical check: format lines, reserve flags, the reserved-bit OR.
    pub canonical: u64,
    /// The ports' enables and field selects.
    pub enables: u64,
    /// The immediates' and offsets' extension to W.
    pub immediates: u64,
    /// The trap checks but the BR checks, in `decode.rs`'s order.
    pub traps: u64,
    /// The BR checks: BR = 0 and a come-from's BR = off.
    pub br_checks: u64,
    /// BNZ/BGTZ's resolve and the next BR, Δ and PC selects.
    pub resolve: u64,
}

impl IdParts {
    /// The parts for `isa`.
    pub fn of(isa: &Isa) -> IdParts {
        let r = isa.reg_bits;
        let reserve: u64 = isa.reserving.iter().map(|n| tree(*n)).sum();
        let used = isa.reserving.iter().filter(|n| **n > 0).count() as u64;
        let a = isa.alias_pairs;
        IdParts {
            opcode: decoder(isa.opcode_bits, isa.legal) + constant(isa.opcode_bits),
            canonical: isa.formats.iter().map(|n| tree(*n)).sum::<u64>()
                + reserve
                + used
                + tree(used)
                + 1,
            enables: isa.users.iter().map(|n| tree(*n)).sum::<u64>()
                + isa.fields.iter().map(|n| tree(*n) * r).sum::<u64>(),
            immediates: 2 * (WORD_BITS - u64::from(OFF16_BITS)) + (WORD_BITS - isa.field_bits),
            traps: isa.reads * constant(r)
                + isa.reads * PARK_FLAG_BITS
                + isa.writes * tree(r)
                + a * equality(r)
                + a
                + tree(a)
                + 2 * tree(WORD_BITS)
                + 2
                + tree(isa.traps),
            br_checks: tree(WORD_BITS) + equality(WORD_BITS),
            resolve: WORD_BITS + 3 * WORD_BITS + WORD_BITS + WORD_BITS,
        }
    }

    /// The first lane's ID logic.
    pub fn lane1(&self) -> u64 {
        self.lane2() + self.br_checks + self.resolve
    }

    /// The second lane's: no resolve (no branch or come-from in a bundle);
    /// the BR checks shared (neither member writes BR).
    pub fn lane2(&self) -> u64 {
        self.opcode + self.canonical + self.enables + self.immediates + self.traps
    }
}

/// One port's index decoder of the `nregs − 1` stored rows. [I]
pub fn port_decoder(isa: &Isa, nregs: usize) -> u64 {
    decoder(isa.reg_bits, nregs.saturating_sub(1) as u64)
}

/// One port's thread select: an AND2 per stored row of each of `threads`
/// contexts. [I]
pub fn thread_select(nregs: usize, threads: usize) -> u64 {
    (nregs.saturating_sub(1) * threads) as u64
}

/// The front end's counts on a core, by lane: logic stages (SE) clocked
/// each cycle and held bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Front {
    /// The first lane's ID logic, SE.
    pub id: u64,
    /// The first lane's ports (decoders and thread selects), SE.
    pub ports: u64,
    /// Of `ports`, the thread selects, SE.
    pub rows: u64,
    /// The first lane's re-decodes, SE.
    pub redecode: u64,
    /// The control's held bits.
    pub bits: u64,
    /// The second lane's ID, ports, re-decodes and bundle check, SE (0
    /// for single issue).
    pub lane2: u64,
    /// Of `lane2`, the thread selects, SE.
    pub lane2_rows: u64,
    /// The second lane's control bits (0 for single issue).
    pub lane2_bits: u64,
    /// A context's stop code, held bits.
    pub stop_bits: u64,
    /// A context's bits read by the read-type ports: (nregs − 1) × the
    /// word and its park flags.
    pub read_bits: u64,
    /// The read-type ports (reads and uncomputes) of every lane.
    pub read_ports: u64,
}

impl Front {
    /// A single-issue core of shape `t` running programs of `nregs`
    /// registers.
    pub fn of(t: &Timing, nregs: usize) -> Front {
        let isa = Isa::get();
        let depth = u64::from(t.depth());
        let rows = isa.ports() * thread_select(nregs, t.threads);
        let n = t.threads as u64;
        let stop_bits = bits_for(isa.traps + 1);
        Front {
            id: IdParts::of(isa).lane1(),
            ports: isa.ports() * port_decoder(isa, nregs) + rows,
            rows,
            redecode: LATER_STAGES.len() as u64 * decoder(isa.opcode_bits, isa.legal),
            bits: n + depth + (depth - 1) + n * stop_bits,
            lane2: 0,
            lane2_rows: 0,
            lane2_bits: 0,
            stop_bits,
            read_bits: nregs.saturating_sub(1) as u64 * READ_SE,
            read_ports: isa.reads + isa.uncomputes,
        }
    }

    /// The same with a second lane: its ID without the resolve and the BR
    /// checks, its own ports and re-decodes, the bundle check as logic, and
    /// a valid and a direction bit per latch.
    pub fn with_second_lane(self, t: &Timing) -> Front {
        let isa = Isa::get();
        let depth = u64::from(t.depth());
        let bundle = BUNDLE_COMPARES * equality(isa.reg_bits)
            + BUNDLE_FLAGS
            + tree(BUNDLE_COMPARES + BUNDLE_FLAGS);
        Front {
            lane2: IdParts::of(isa).lane2() + self.ports + self.redecode + bundle,
            lane2_rows: self.rows,
            lane2_bits: depth + depth - 1,
            read_ports: 2 * self.read_ports,
            ..self
        }
    }

    /// The sensitivity: the same without the thread selects (each port its
    /// decoder only).
    pub fn without_thread_select(self) -> Front {
        Front {
            ports: self.ports - self.rows,
            rows: 0,
            lane2: self.lane2 - self.lane2_rows,
            lane2_rows: 0,
            ..self
        }
    }
}

/// The front end's ledger lines of a run (joules, low and high).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lines {
    /// The first lane's ID logic.
    pub id: (f64, f64),
    /// ID's PC add, one adder pass per cycle when clocked.
    pub pc_add: (f64, f64),
    /// The register file's ports: decoders and thread selects, and the
    /// read stages of every operand read and uncompute (both lanes).
    pub rf_ports: (f64, f64),
    /// The first lane's re-decodes and the control's held bits.
    pub control: (f64, f64),
    /// The second lane's front end (dual issue).
    pub lane2: (f64, f64),
    /// #404's [I] proxy for the second lane's ports and bundle check, as
    /// held bits: replaced by `lane2`, so taken off the core.
    pub lane2_proxy: (f64, f64),
    /// Sensitivity, not in the core: the per-context share (thread-select
    /// rows and stop codes) of the context-cycles stopped, were it to stop
    /// with its contexts ([`stoppable`]); 0 unless idle contexts stop.
    pub stoppable: (f64, f64),
    /// Sensitivity, not in the core: the further read stages' gate load on
    /// the ring nodes, the upper side [I] ([`read_gates`]).
    pub read_gates: (f64, f64),
}

/// The per-context share of the front end over `stopped` context-cycles
/// (low end, high end): each context's thread-select rows of every lane
/// (SE) and its stop code (held bits).
pub fn stoppable(bits: &Bits, p: &Prices, eta: f64, stopped: (u64, u64)) -> (f64, f64) {
    let f = &bits.front;
    let rows = ((f.rows + f.lane2_rows) / bits.contexts) as f64;
    let (s, h) = (p.stage_at(eta), p.hold_at(eta));
    let per = (
        rows * s.0 + f.stop_bits as f64 * h.0,
        rows * s.1 + f.stop_bits as f64 * h.1,
    );
    (per.0 * stopped.0 as f64, per.1 * stopped.1 as f64)
}

/// The upper side [I] of the further read stages' gate load on the ring
/// nodes, on `contexts`, the contexts' hold energy as held: per further
/// read-type port, two of the ring's stages' share of each read bit's hold.
pub fn read_gates(bits: &Bits, p: &Prices, contexts: (f64, f64)) -> (f64, f64) {
    let f = &bits.front;
    let share = READ_GATE_NODES as f64 / p.restart.stages as f64
        * f.read_ports.saturating_sub(1) as f64
        * f.read_bits as f64
        / bits.context as f64;
    times(contexts, share)
}

fn times(x: (f64, f64), n: f64) -> (f64, f64) {
    (x.0 * n, x.1 * n)
}

impl Lines {
    /// The lines of `ev` on a core of `bits` at `p` and `eta`. Clocked:
    /// every logic stage pulses every cycle (2LAL has no idle state), each
    /// lane's front end each cycle. Ideal: each lane's per instruction it
    /// decodes (the first lane's every decode but the bundles' second
    /// members). Held bits and read pulses always as counted.
    pub fn of(ev: &Events, bits: &Bits, p: &Prices, eta: f64, gating: Gating) -> Lines {
        let f = &bits.front;
        let cycles = ev.cycles as f64;
        let (n1, n2) = match gating {
            Gating::Clocked => (cycles, cycles * f64::from(bits.lane2 > 0)),
            Gating::Ideal => ((ev.decodes - ev.bundles) as f64, ev.bundles as f64),
        };
        let (s, h) = (p.stage_at(eta), p.hold_at(eta));
        let reads = (ev.id_reads + ev.wb_uncomputes) as f64 * READ_SE as f64;
        let add = |a: (f64, f64), b: (f64, f64)| (a.0 + b.0, a.1 + b.1);
        Lines {
            id: times(s, n1 * f.id as f64),
            pc_add: times(p.pass_at(eta), n1),
            rf_ports: times(s, n1 * f.ports as f64 + reads),
            control: add(
                times(s, n1 * f.redecode as f64),
                times(h, cycles * f.bits as f64),
            ),
            lane2: add(
                times(s, n2 * f.lane2 as f64),
                times(h, cycles * f.lane2_bits as f64),
            ),
            lane2_proxy: times(h, cycles * bits.lane2_proxy as f64),
            stoppable: (0.0, 0.0),
            read_gates: (0.0, 0.0),
        }
    }

    /// What the lines add to the core: every block, less #404's proxy.
    pub fn added(&self) -> (f64, f64) {
        let (a, b) = (self.lane1(), self.lane2_added());
        (a.0 + b.0, a.1 + b.1)
    }

    /// The first lane's front end: ID, the PC add, the ports with the read
    /// pulses of both lanes' operands, the control.
    pub fn lane1(&self) -> (f64, f64) {
        let parts = [self.id, self.pc_add, self.rf_ports, self.control];
        parts.iter().fold((0.0, 0.0), |a, x| (a.0 + x.0, a.1 + x.1))
    }

    /// What pricing the second lane the first lane's way (#413) adds to
    /// the core figure: its front end, less #404's proxy (0 for single
    /// issue). The same line in the restated core and in #413's figure;
    /// the second lane's operand reads pulse in `rf_ports`, not in it.
    pub fn lane2_added(&self) -> (f64, f64) {
        (
            self.lane2.0 - self.lane2_proxy.0,
            self.lane2.1 - self.lane2_proxy.1,
        )
    }

    /// The front end of one clocked cycle of a core of `bits` with no
    /// operand read: what a full barrel's slot adds before its reads.
    pub fn cycle(bits: &Bits, p: &Prices, eta: f64) -> (f64, f64) {
        let one = Events {
            cycles: 1,
            ..Events::default()
        };
        Lines::of(&one, bits, p, eta, Gating::Clocked).added()
    }
}

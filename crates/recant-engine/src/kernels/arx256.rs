//! ARX-256 (`crate::arx256`, **research-only**) in CTR mode on the array:
//! one block per PE, on the four corner PEs, each PE's code issued
//! staggered ([`super::stagger`]) at its own phase of 4, so that the four
//! PEs keep one addition and three one-level operations in every cycle of
//! the rounds: the same rail load every cycle (`tank_trace`).
//!
//! A PE holds the block in r1..r8, the key in r9..r16 and a data word in
//! r17. Its code: receive the CTR block and the key from its edge port;
//! the permutation's steps, each one PE operation (`XOR`, `ADD`, `ROTL`;
//! a key XOR is `XOR` of a key register); then for each block word with a
//! data word, receive it into r17, XOR the block word into it and send it
//! (the ciphertext word), and send every block word (the keystream) and
//! every key word back. The run ends with every register 0: no ancilla,
//! no copy, nothing left behind. The staggered order puts the port moves
//! where they are needed, so a PE's input stream is in the order its
//! receives issue ([`Mapped::sends`] names what each output word is).

use super::stagger::order;
use super::{KernelError, Plan, Run};
use crate::arx256::{self, Step, WORDS};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};

/// The adder-issue period: PEs at phases 0..4 keep one addition a cycle.
pub const PERIOD: usize = 4;
/// Additions per round: two quarter rounds of four.
pub const ADDS_PER_ROUND: usize = 8;
/// The most data one run maps: four blocks.
pub const MAX_DATA: usize = 4 * arx256::BLOCK_BYTES;

/// Block word `j`'s register.
fn x(j: usize) -> Reg {
    Reg::r(1 + j as u8)
}

/// Key word `j`'s register.
fn k(j: usize) -> Reg {
    Reg::r(9 + j as u8)
}

/// The data word's register.
const DATA: Reg = Reg::r(17);

/// What an output word of a PE is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// The ciphertext of block word `j`.
    Cipher(usize),
    /// Block word `j` of the permutation (the keystream).
    Stream(usize),
    /// Key word `j`, returned.
    Key(usize),
}

/// A word of a PE's code: an operation, and the input word it takes (a
/// receive) or the output word it makes (a send).
#[derive(Clone, Copy, Debug)]
enum Item {
    Op(Op),
    In(Reg, u32),
    Out(Reg, Out),
}

/// The PEs of blocks 0..4: the corners, each at its own phase.
pub fn pes(topo: Topology) -> [usize; 4] {
    let (r, c) = (topo.rows - 1, topo.cols - 1);
    [topo.pe(0, 0), topo.pe(0, c), topo.pe(r, 0), topo.pe(r, c)]
}

/// A mapped CTR run: the plan, and per block its PE, port and what each
/// output word is, in order, and the cycles of its additions.
#[derive(Clone, Debug)]
pub struct Mapped {
    /// The configuration and input streams.
    pub plan: Plan,
    /// Per block: (PE, port, its output words in order).
    pub sends: Vec<(usize, usize, Vec<Out>)>,
    /// Per block: the cycle of each of its additions, in code order
    /// ([`ADDS_PER_ROUND`] a round).
    pub adds: Vec<Vec<u64>>,
}

/// The code of one block: the CTR block `xs` and key `ks` in, the steps,
/// `data` words XORed, everything out.
fn code(xs: &[u32; WORDS], ks: &[u32; WORDS], data: &[u32]) -> Vec<Item> {
    let mut c: Vec<Item> = (0..WORDS).map(|j| Item::In(x(j), xs[j])).collect();
    c.extend((0..WORDS).map(|j| Item::In(k(j), ks[j])));
    for s in arx256::steps(arx256::ROUNDS, arx256::Mutant::None) {
        c.push(Item::Op(match s {
            Step::Key { d, k: i } => Op::Xor { d: x(d), s: k(i) },
            Step::Add { d, s } => Op::Add { d: x(d), s: x(s) },
            Step::Xor { d, s } => Op::Xor { d: x(d), s: x(s) },
            Step::Rotl { d, n } => Op::Rotl {
                d: x(d),
                sh: n as u8,
            },
        }));
    }
    for j in 0..WORDS {
        if let Some(&w) = data.get(j) {
            c.push(Item::In(DATA, w));
            c.push(Item::Op(Op::Xor { d: DATA, s: x(j) }));
            c.push(Item::Out(DATA, Out::Cipher(j)));
        }
        c.push(Item::Out(x(j), Out::Stream(j)));
    }
    c.extend((0..WORDS).map(|j| Item::Out(k(j), Out::Key(j))));
    c
}

/// The operation of `item` on a PE whose port is toward `dir`.
fn op(item: Item, dir: Dir) -> Op {
    match item {
        Item::Op(op) => op,
        Item::In(d, _) => Op::Recv { d, dir },
        Item::Out(s, _) => Op::Send { dir, s },
    }
}

/// Map the CTR encryption of `data` (1 to [`MAX_DATA`] bytes) from block
/// `counter` on under `key`, one block per corner PE.
pub fn encrypt_plan(
    key: &[u8; 32],
    counter: u32,
    nonce: &[u8; 12],
    data: &[u8],
) -> Result<Mapped, KernelError> {
    if data.is_empty() || data.len() > MAX_DATA {
        return Err(KernelError::Map(format!("need 1..={MAX_DATA} bytes")));
    }
    let topo = Topology::DEFAULT;
    let ks: [u32; WORDS] = arx256::words(key);
    let mut padded = data.to_vec();
    padded.resize(data.len().div_ceil(4) * 4, 0);
    let dwords: Vec<u32> = padded
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
        .collect();
    let mut seg = SegmentBuilder::new(topo.pes());
    let (mut inputs, mut sends, mut adds) = (Vec::new(), Vec::new(), Vec::new());
    for (bi, chunk) in dwords.chunks(WORDS).enumerate() {
        let pe = pes(topo)[bi];
        let (dir, port) = topo.first_port(pe).expect("a corner PE has a port");
        let xs = arx256::ctr_block(counter.wrapping_add(bi as u32), nonce);
        let items = code(&xs, &ks, chunk);
        let ops: Vec<Op> = items.iter().map(|&i| op(i, dir)).collect();
        let (mut words, mut outs, mut at_add) = (Vec::new(), Vec::new(), Vec::new());
        for (cycle, at) in order(&ops, bi % PERIOD, PERIOD).into_iter().enumerate() {
            let Some(i) = at else { continue };
            seg.place(pe, cycle, ops[i]);
            match items[i] {
                Item::In(_, w) => words.push(w),
                Item::Out(_, o) => outs.push(o),
                Item::Op(Op::Add { .. }) => at_add.push(cycle as u64),
                Item::Op(_) => {}
            }
        }
        inputs.push((port, words));
        sends.push((pe, port, outs));
        adds.push(at_add);
    }
    let mut config = Config::new(topo);
    config.segments.push(seg.finish(1));
    Ok(Mapped {
        plan: Plan { config, inputs },
        sends,
        adds,
    })
}

/// What one block's PE sent: ciphertext words (as many as it had data
/// words), the keystream block, the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unloaded {
    /// The ciphertext words.
    pub cipher: Vec<u32>,
    /// The permuted block.
    pub stream: [u32; WORDS],
    /// The key words, returned.
    pub key: [u32; WORDS],
}

/// Each block's output words of a finished run of `m`.
pub fn unload(run: &Run, m: &Mapped) -> Vec<Unloaded> {
    m.sends
        .iter()
        .map(|(_, port, outs)| {
            let words = run.engine.output(*port);
            let mut u = Unloaded {
                cipher: vec![0; outs.iter().filter(|o| matches!(o, Out::Cipher(_))).count()],
                stream: [0; WORDS],
                key: [0; WORDS],
            };
            for (o, &w) in outs.iter().zip(words) {
                match *o {
                    Out::Cipher(j) => u.cipher[j] = w,
                    Out::Stream(j) => u.stream[j] = w,
                    Out::Key(j) => u.key[j] = w,
                }
            }
            u
        })
        .collect()
}

/// Map and run the CTR encryption of `data`: the ciphertext, the run and
/// its mapping.
pub fn encrypt(
    key: &[u8; 32],
    counter: u32,
    nonce: &[u8; 12],
    data: &[u8],
) -> Result<(Vec<u8>, Run, Mapped), KernelError> {
    let m = encrypt_plan(key, counter, nonce, data)?;
    let run = m.plan.execute()?;
    let ct: Vec<u8> = unload(&run, &m)
        .iter()
        .flat_map(|u| u.cipher.iter().flat_map(|w| w.to_le_bytes()))
        .take(data.len())
        .collect();
    Ok((ct, run, m))
}

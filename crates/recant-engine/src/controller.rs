//! The RISC-V controller's view of the array: a typed API (configure,
//! stream in, run, stream out, counters) and the memory map that exposes
//! it on the controller's bus (spec/engine/README.md, "Controller
//! interface"). The map's addresses are the constants below; the
//! generated `spec/engine/MODEL.md` lists them.

use crate::array::{Array, Fault, State};
use crate::config::{Config, ConfigError};
use crate::counters::Counters;
use crate::image::from_image;

/// `ID` (read): the engine's identification word.
pub const ID: u32 = 0x000;
/// `CTRL` (write): bit 0 START, bit 1 BACKWARD (direction of the run START
/// begins), bit 2 IRQ_ENABLE (stays set), bit 3 IRQ_CLEAR, bit 4
/// IRQ_DISABLE.
pub const CTRL: u32 = 0x004;
/// `STATUS` (read): bit 0 DONE, bit 1 FAULT, bit 2 IRQ_PENDING, bit 3
/// CONFIGURED.
pub const STATUS: u32 = 0x008;
/// `RUN_CYCLES` (read/write): the number of cycles START runs.
pub const RUN_CYCLES: u32 = 0x00C;
/// `CYCLE_LO`, `CYCLE_HI` (read): the array's cycle count.
pub const CYCLE_LO: u32 = 0x010;
/// High word of the cycle count.
pub const CYCLE_HI: u32 = 0x014;
/// `FAULT` (read): fault code (0 none, else [`crate::array::FaultKind::code`])
/// in bits 0–7, faulting PE in bits 8–15.
pub const FAULT: u32 = 0x018;
/// `CONFIG_DATA` (write): appends one image word.
pub const CONFIG_DATA: u32 = 0x01C;
/// `CONFIG_CTRL` (write): bit 0 BEGIN (discard the image so far), bit 1
/// COMMIT (decode and load it; STATUS.CONFIGURED tells whether it loaded).
pub const CONFIG_CTRL: u32 = 0x020;
/// `PORT_IN[p]` at `PORT_BASE + 8p` (write): push a word onto port p's
/// input FIFO.
pub const PORT_BASE: u32 = 0x100;
/// `PORT_OUT[p]` at `PORT_BASE + 8p + 4` (read): pop port p's oldest
/// output word (0 if empty: read `PORT_COUNT[p]` first).
pub const PORT_OUT_OFFSET: u32 = 4;
/// `PORT_COUNT[p]` at `COUNT_BASE + 4p` (read): words waiting in port p's
/// output FIFO.
pub const COUNT_BASE: u32 = 0x200;
/// The most edge ports the map reaches (`PORT_BASE` to `COUNT_BASE`, stride
/// 8); `COMMIT` refuses a larger shape.
pub const MAX_PORTS: usize = ((COUNT_BASE - PORT_BASE) / 8) as usize;
/// The most PEs the 8-bit PE field of `FAULT` names.
pub const MAX_PES: usize = 256;
/// The value of `ID`.
pub const ID_VALUE: u32 = 0x454E_4731;

/// The memory map, for the generated table: (name, offset, access, meaning).
pub const MAP: [(&str, u32, &str, &str); 12] = [
    ("ID", ID, "R", "identification word"),
    (
        "CTRL",
        CTRL,
        "W",
        "START, BACKWARD, IRQ_ENABLE, IRQ_CLEAR, IRQ_DISABLE",
    ),
    (
        "STATUS",
        STATUS,
        "R",
        "DONE, FAULT, IRQ_PENDING, CONFIGURED",
    ),
    ("RUN_CYCLES", RUN_CYCLES, "RW", "cycles one START runs"),
    ("CYCLE_LO", CYCLE_LO, "R", "cycle count, low word"),
    ("CYCLE_HI", CYCLE_HI, "R", "cycle count, high word"),
    ("FAULT", FAULT, "R", "fault code and PE"),
    ("CONFIG_DATA", CONFIG_DATA, "W", "append one image word"),
    ("CONFIG_CTRL", CONFIG_CTRL, "W", "BEGIN, COMMIT"),
    ("PORT_IN[p]", PORT_BASE, "W", "push to port p (stride 8)"),
    (
        "PORT_OUT[p]",
        PORT_BASE + PORT_OUT_OFFSET,
        "R",
        "pop from port p (stride 8; 0 if empty)",
    ),
    (
        "PORT_COUNT[p]",
        COUNT_BASE,
        "R",
        "port p output words (stride 4)",
    ),
];

/// The array behind its controller interface.
#[derive(Clone, Debug, Default)]
pub struct Engine {
    array: Option<Array>,
    image: Vec<u32>,
    run_cycles: u32,
    fault: Option<Fault>,
    irq_enable: bool,
    irq: bool,
}

impl Engine {
    /// An unconfigured engine.
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Load a configuration (cycle 0, empty FIFOs).
    pub fn configure(&mut self, cfg: Config) -> Result<(), ConfigError> {
        self.array = Some(Array::new(cfg)?);
        self.fault = None;
        Ok(())
    }

    /// The loaded array; panics if unconfigured.
    pub fn array(&self) -> &Array {
        self.array.as_ref().expect("engine not configured")
    }

    fn array_mut(&mut self) -> &mut Array {
        self.array.as_mut().expect("engine not configured")
    }

    /// The reversible state.
    pub fn state(&self) -> &State {
        self.array().state()
    }

    /// The counters.
    pub fn counters(&self) -> &Counters {
        self.array().counters()
    }

    /// Stream words into edge port `port`.
    pub fn push(&mut self, port: usize, words: &[u32]) {
        self.array_mut().push(port, words);
    }

    /// Port `port`'s output words, oldest first, without removing them.
    pub fn output(&self, port: usize) -> &[u32] {
        &self.state().outputs[port]
    }

    /// Remove and return port `port`'s output words.
    pub fn drain(&mut self, port: usize) -> Vec<u32> {
        self.array_mut().drain(port)
    }

    /// Run up to `cycles` cycles forward (backward if `backward`); stops
    /// early when the configuration is done (or at cycle 0 backward).
    /// Returns the cycles run. A fault stops the run and is kept.
    pub fn run(&mut self, cycles: u64, backward: bool) -> Result<u64, Fault> {
        let array = self.array_mut();
        let mut ran = 0;
        let result = loop {
            if ran == cycles {
                break Ok(ran);
            }
            match if backward {
                array.step_back()
            } else {
                array.step()
            } {
                Ok(true) => ran += 1,
                Ok(false) => break Ok(ran),
                Err(f) => break Err(f),
            }
        };
        self.fault = result.err();
        self.irq |= self.irq_enable;
        result
    }

    /// Run the whole configuration forward.
    pub fn run_all(&mut self) -> Result<u64, Fault> {
        let n = self.array().config().cycles();
        self.run(n, false)
    }

    /// A bus write.
    pub fn write32(&mut self, addr: u32, v: u32) {
        match addr {
            CTRL => {
                if v & 4 != 0 {
                    self.irq_enable = true;
                }
                if v & 16 != 0 {
                    self.irq_enable = false;
                }
                if v & 8 != 0 {
                    self.irq = false;
                }
                if v & 1 != 0 && self.array.is_some() {
                    let _ = self.run(u64::from(self.run_cycles), v & 2 != 0);
                }
            }
            RUN_CYCLES => self.run_cycles = v,
            CONFIG_DATA => self.image.push(v),
            CONFIG_CTRL => {
                if v & 1 != 0 {
                    self.image.clear();
                }
                if v & 2 != 0 {
                    let image = std::mem::take(&mut self.image);
                    self.array = from_image(&image)
                        .ok()
                        .filter(|c| c.topo.ports() <= MAX_PORTS && c.topo.pes() <= MAX_PES)
                        .and_then(|c| Array::new(c).ok());
                    self.fault = None;
                }
            }
            a if (PORT_BASE..COUNT_BASE).contains(&a) && (a - PORT_BASE).is_multiple_of(8) => {
                let port = ((a - PORT_BASE) / 8) as usize;
                if let Some(arr) = self
                    .array
                    .as_mut()
                    .filter(|x| port < x.config().topo.ports())
                {
                    arr.push(port, &[v]);
                }
            }
            _ => {}
        }
    }

    /// A bus read. Reading `PORT_OUT[p]` pops the word.
    pub fn read32(&mut self, addr: u32) -> u32 {
        let ports = self.array.as_ref().map_or(0, |a| a.config().topo.ports());
        match addr {
            ID => ID_VALUE,
            STATUS => {
                let done = self.array.as_ref().is_some_and(Array::done);
                u32::from(done)
                    | u32::from(self.fault.is_some()) << 1
                    | u32::from(self.irq) << 2
                    | u32::from(self.array.is_some()) << 3
            }
            RUN_CYCLES => self.run_cycles,
            CYCLE_LO => self.array.as_ref().map_or(0, |a| a.state().cycle as u32),
            CYCLE_HI => self
                .array
                .as_ref()
                .map_or(0, |a| (a.state().cycle >> 32) as u32),
            FAULT => self.fault.map_or(0, |f| f.kind.code() | (f.pe as u32) << 8),
            a if (PORT_BASE..COUNT_BASE).contains(&a) && (a - PORT_BASE) % 8 == PORT_OUT_OFFSET => {
                let port = ((a - PORT_BASE) / 8) as usize;
                match self.array.as_mut() {
                    Some(arr) if port < ports && !arr.state().outputs[port].is_empty() => {
                        arr.drain_one(port)
                    }
                    _ => 0,
                }
            }
            a if a >= COUNT_BASE && ((a - COUNT_BASE) / 4) < ports as u32 && a % 4 == 0 => {
                let port = ((a - COUNT_BASE) / 4) as usize;
                self.output(port).len() as u32
            }
            _ => 0,
        }
    }
}

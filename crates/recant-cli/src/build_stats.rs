//! `recant build --stats` and `--json`: what the compiled PISA-T program
//! holds, and the `recant.build.v1` object that reports it.

use recant_backend::Compiled;
use recant_backend::regs::Home;
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_syntax::render::string;

/// The instruction families, in report order.
pub const FAMILIES: [&str; 9] = [
    "alu", "shift", "branch", "memory", "swap", "park", "io", "burn", "control",
];

/// The family index (into [`FAMILIES`]) of `i`.
fn family(i: Instr) -> usize {
    match i {
        Instr::Add { .. }
        | Instr::Sub { .. }
        | Instr::Xor { .. }
        | Instr::Neg { .. }
        | Instr::Addi { .. }
        | Instr::Xori { .. }
        | Instr::Andx { .. }
        | Instr::Orx { .. }
        | Instr::Mac { .. }
        | Instr::Sltux { .. } => 0,
        Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. } => 1,
        Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Bra { .. }
        | Instr::Cbra { .. }
        | Instr::Swapbr { .. } => 2,
        Instr::Exch { .. } | Instr::Mxor { .. } => 3,
        Instr::Swap { .. } | Instr::Cswap { .. } => 4,
        Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. } => 5,
        Instr::In { .. } | Instr::Out { .. } => 6,
        Instr::Burn { .. } => 7,
        Instr::Halt | Instr::Illegal => 8,
    }
}

/// The counts of one compiled program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Program words.
    pub instructions: usize,
    /// Store variables.
    pub vars: usize,
    /// Variables homed in registers.
    pub registers: usize,
    /// Variables homed in data words.
    pub spills: usize,
    /// Instructions per family, in [`FAMILIES`] order.
    pub families: [usize; 9],
}

impl Stats {
    /// The counts of `c`.
    pub fn of(c: &Compiled) -> Stats {
        let prog = &c.program.machine.prog;
        let mut families = [0; 9];
        for w in prog {
            families[family(decode(*w))] += 1;
        }
        let layout = c.layout;
        let spills = (0..layout.vars())
            .filter(|v| matches!(layout.home(*v), Home::Word(_)))
            .count();
        Stats {
            instructions: prog.len(),
            vars: layout.vars(),
            registers: layout.vars() - spills,
            spills,
            families,
        }
    }

    /// The `BURN` instructions.
    pub fn burns(&self) -> usize {
        self.families[7]
    }

    /// The summary `--stats` prints for people.
    pub fn human(&self, file: &str, msize: u32) -> String {
        let fams: Vec<String> = FAMILIES
            .iter()
            .zip(self.families)
            .map(|(n, c)| format!("{n} {c}"))
            .collect();
        let zero = match self.burns() {
            0 => "yes",
            _ => "no",
        };
        format!(
            "build: {file}: {} instructions, {} vars ({} registers, {} spills), msize {msize}\n\
             families: {}\nzero-burn: {zero} ({} burn instructions)\n",
            self.instructions,
            self.vars,
            self.registers,
            self.spills,
            fams.join(", "),
            self.burns(),
        )
    }
}

/// What a `recant.build.v1` object reports besides the [`Stats`].
pub struct Report<'a> {
    /// The build passed its gates.
    pub ok: bool,
    /// The source file.
    pub file: &'a str,
    /// The `-o` file.
    pub out: Option<&'a str>,
    /// `--opt` was given.
    pub opt: bool,
    #[doc = "`--opt-pebble` was given: the object then says `\"opt_pebble\":true`."]
    pub opt_pebble: bool,
    #[doc = "`--opt-park` was given: the object then says `\"opt_park\":true`."]
    pub opt_park: bool,
    #[doc = "`--opt-sched` was given: the object then says `\"opt_sched\":true`."]
    pub opt_sched: bool,
    /// The data memory's size.
    pub msize: u32,
    /// The assembly, when it goes in the object.
    pub asm: Option<&'a str>,
}

/// One `recant.build.v1` JSON object, newline-terminated.
pub fn json(s: &Stats, r: &Report<'_>) -> String {
    let opt_str = |v: Option<&str>| v.map_or_else(|| "null".to_string(), string);
    let fams: Vec<String> = FAMILIES
        .iter()
        .zip(s.families)
        .map(|(n, c)| format!("\"{n}\":{c}"))
        .collect();
    format!(
        "{{\"schema\":\"recant.build.v1\",\"ok\":{},\"file\":{},\"out\":{},\"opt\":{},\
         \"msize\":{},\"instructions\":{},\"vars\":{},\"registers\":{},\"spills\":{},\
         \"families\":{{{}}},\"burn_instructions\":{},\"zero_burn\":{},{}{}{}\"asm\":{}}}\n",
        r.ok,
        string(r.file),
        opt_str(r.out),
        r.opt,
        r.msize,
        s.instructions,
        s.vars,
        s.registers,
        s.spills,
        fams.join(","),
        s.burns(),
        s.burns() == 0,
        match r.opt_pebble {
            true => "\"opt_pebble\":true,",
            false => "",
        },
        match r.opt_park {
            true => "\"opt_park\":true,",
            false => "",
        },
        match r.opt_sched {
            true => "\"opt_sched\":true,",
            false => "",
        },
        opt_str(r.asm),
    )
}

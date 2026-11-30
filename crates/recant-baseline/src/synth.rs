//! The yosys synthesis script: the core ([`Core`]) with its parameters,
//! read by its front end ([`front_end`]), flattened and mapped onto the
//! ASAP7 RVT TT cells, in the order of the
//! ORFS synthesis steps (flop mapping, ABC with the clock period as its
//! delay target, tie cells, buffered ports). For the clock-gated design,
//! yosys's `clockgate` runs before flop mapping, on the generic flops that
//! still carry their enables: each group of flops with the same clock and
//! enable becomes an ICG cell from the flop Liberty file and enable-less
//! flops (its scan-enable pin tied low).
//!
//! CV32E40P (Baseline B) does not meet 500 MHz with yosys's default
//! mapping: its single-cycle multiplier and EX-to-ID forwarding paths are
//! deep. Its script ([`TimingDrive::Speed`]) builds the multipliers with
//! Booth encoding (`synth -booth`) and maps with ABC's speed script
//! [`ABC_SPEED`] (the ORFS one's mapping passes, then load-aware
//! buffering and gate sizing). PicoRV32 keeps the default mapping
//! ([`TimingDrive::Default`]), so Baseline A's netlist does not change.

use crate::core::Core;
use crate::design::{self, Gating};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The core's RTL: PicoRV32's one Verilog file, or CV32E40P's SystemVerilog
/// sources, include directory and wrapper ([`crate::cv32_wrap`]).
#[derive(Clone, Debug)]
pub enum Rtl {
    /// `picorv32.v`.
    PicoRV32(PathBuf),
    /// The CV32E40P sources (packages first), the include directory and
    /// the wrapper file.
    Cv32e40p {
        /// [`crate::cv32_wrap::sources`].
        sources: Vec<PathBuf>,
        /// `rtl/include`.
        include: PathBuf,
        /// The written [`crate::cv32_wrap::wrapper`].
        wrapper: PathBuf,
    },
}

impl Rtl {
    /// The core this RTL is.
    pub fn core(&self) -> Core {
        match self {
            Rtl::PicoRV32(_) => Core::PicoRV32,
            Rtl::Cv32e40p { .. } => Core::Cv32e40p,
        }
    }
}

/// The commands that read the core and elaborate its top module with its
/// parameters ([`Core::params`]): yosys's own Verilog front end for
/// PicoRV32, the yosys-slang plugin (`read_slang`, SystemVerilog) for
/// CV32E40P, whose parameters the wrapper sets. Cells the RTL instantiates
/// (the wrapper's clock gate) must be read before, as `read_liberty -lib`.
pub fn front_end(rtl: &Rtl) -> String {
    let top = rtl.core().top();
    match rtl {
        Rtl::PicoRV32(file) => {
            let params: String = rtl
                .core()
                .params()
                .iter()
                .map(|(k, v)| format!(" -chparam {k} {v}"))
                .collect();
            format!(
                "read_verilog -defer {}\nhierarchy -check -top {top}{params}\n",
                file.display()
            )
        }
        Rtl::Cv32e40p {
            sources,
            include,
            wrapper,
        } => {
            let files: String = sources
                .iter()
                .chain([wrapper])
                .map(|f| format!(" {}", f.display()))
                .collect();
            format!(
                "plugin -i slang\nread_slang -I {} --top {top}{files}\nhierarchy -check -top {top}\n",
                include.display()
            )
        }
    }
}

/// How hard synthesis works for timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingDrive {
    /// `synth` and `abc -D` with ABC's default script (Baseline A).
    Default,
    /// `synth -booth` and `abc -D` with [`ABC_SPEED`] (Baseline B).
    Speed,
}

/// The core's synthesis effort.
pub fn timing_drive(core: Core) -> TimingDrive {
    match core {
        Core::PicoRV32 => TimingDrive::Default,
        Core::Cv32e40p => TimingDrive::Speed,
    }
}

/// ABC's speed script: three delay-oriented mapping rounds (`&dch`,
/// `&syn2`/`&synch2` choices, `&nf`), then buffering and sizing with
/// ABC's load-aware timing (`buffer`, `upsize`, `dnsize`), each for the
/// best delay it can reach (≈1 475 ps on CV32E40P). It gives no delay
/// target: yosys fills in `{D}` only in its own script string, which runs
/// this file with `source`, and a real target below the reachable delay
/// makes `&nf` map for area instead (2 063 ps at `-D 1200`). A file:
/// yosys scripts split commands at `;`.
pub const ABC_SPEED: &str = "strash
dretime
&get -n
&st
&dch
&nf
&put
&get -n
&st
&syn2
&if -g
&st
&synch2
&nf
&put
&get -n
&st
&dch
&nf
&put
buffer -c
topo
stime -c
upsize -c
dnsize -c
stime -p
";

fn dont_use_flags(gating: Gating) -> String {
    gating
        .dont_use()
        .iter()
        .map(|c| format!(" -dont_use {c}"))
        .collect()
}

/// The script; `libs` are the unpacked Liberty files, `seq` the flop one;
/// `abc_speed` is where the caller wrote [`ABC_SPEED`] when the core's
/// drive is [`TimingDrive::Speed`].
pub fn script(
    gating: Gating,
    rtl: &Rtl,
    (libs, seq): (&[&Path], &Path),
    (netlist, stat, abc_speed): (&Path, &Path, &Path),
) -> String {
    let dont_use = || dont_use_flags(gating);
    let mut s = String::new();
    for l in libs {
        let _ = writeln!(s, "read_liberty -lib {}", l.display());
    }
    s.push_str(&front_end(rtl));
    let drive = timing_drive(rtl.core());
    let booth = if drive == TimingDrive::Speed {
        " -booth"
    } else {
        ""
    };
    let _ = writeln!(s, "synth -top {} -flatten{booth}", rtl.core().top());
    s.push_str("opt -purge\n");
    if gating == Gating::Gated {
        let _ = writeln!(
            s,
            "clockgate -liberty {}{} -min_net_size {}",
            seq.display(),
            dont_use(),
            design::ICG_MIN_FLOPS
        );
    }
    let _ = writeln!(s, "dfflibmap -liberty {}{}", seq.display(), dont_use());
    s.push_str("opt\n");
    let liberty: String = libs
        .iter()
        .map(|l| format!(" -liberty {}", l.display()))
        .collect();
    let abc_script = match drive {
        TimingDrive::Default => String::new(),
        TimingDrive::Speed => format!(" -script {}", abc_speed.display()),
    };
    let _ = writeln!(
        s,
        "abc -D {}{abc_script}{liberty}{}",
        design::PERIOD_PS,
        dont_use()
    );
    let _ = writeln!(
        s,
        "hilomap -singleton -hicell {} H -locell {} L",
        design::TIE_HI,
        design::TIE_LO
    );
    s.push_str("setundef -zero\nsplitnets\nopt_clean -purge\n");
    let _ = writeln!(s, "insbuf -buf {} A Y", design::MIN_BUF);
    s.push_str("check -assert\n");
    let _ = writeln!(s, "tee -o {} stat{liberty}", stat.display());
    let _ = writeln!(
        s,
        "write_verilog -noattr -noexpr -nohex -nodec {}",
        netlist.display()
    );
    s
}

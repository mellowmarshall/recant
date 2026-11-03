//! Where `scripts/baseline/setup.sh` puts the tools and inputs, and how to
//! run them. Everything lives under `RECANT_TOOLS` (default in
//! `config/tools-dir`), outside the repository.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The default tools directory, from `config/tools-dir` (the one source
/// the setup scripts read too).
const DEFAULT_TOOLS: &str = include_str!("../../../config/tools-dir");

/// The OSS CAD Suite release that provides yosys and Icarus Verilog.
pub const OSS_CAD_SUITE: &str = "oss-cad-suite-20261101";

/// OpenROAD's thread count: a share of a shared desktop, not all of it.
pub const OPENROAD_THREADS: &str = "4";

/// The lowest scheduling priority: every tool runs under `nice -n 19`.
const NICE: &str = "19";

/// `program` under `nice -n` [`NICE`].
fn niced(program: PathBuf) -> Command {
    let mut c = Command::new("nice");
    c.args(["-n", NICE]).arg(program);
    c
}

/// The tools and inputs of the baseline flow.
#[derive(Clone, Debug)]
pub struct Tools {
    root: PathBuf,
}

impl Tools {
    /// The tools directory: `RECANT_TOOLS`, or the default in `config/tools-dir`.
    pub fn from_env() -> Self {
        let root = std::env::var_os("RECANT_TOOLS")
            .map_or_else(|| PathBuf::from(DEFAULT_TOOLS.trim()), PathBuf::from);
        Tools { root }
    }

    fn cad_bin(&self, tool: &str) -> PathBuf {
        self.root
            .join("prefix")
            .join(OSS_CAD_SUITE)
            .join("oss-cad-suite/bin")
            .join(tool)
    }

    /// yosys, from the OSS CAD Suite.
    pub fn yosys(&self) -> Command {
        niced(self.cad_bin("yosys"))
    }

    /// The Icarus Verilog compiler, from the OSS CAD Suite.
    pub fn iverilog(&self) -> Command {
        niced(self.cad_bin("iverilog"))
    }

    /// The Icarus Verilog runtime, from the OSS CAD Suite.
    pub fn vvp(&self) -> Command {
        niced(self.cad_bin("vvp"))
    }

    /// OpenROAD (the Ubuntu 24.04 package, unpacked), with the libraries
    /// it needs from the unpacked dependency packages; no GUI;
    /// [`OPENROAD_THREADS`] threads.
    pub fn openroad(&self) -> Command {
        let p = self.root.join("prefix");
        let libs = [
            p.join("or-deps/usr/lib/x86_64-linux-gnu"),
            p.join("openroad/opt/or-tools/lib"),
        ];
        let mut c = niced(p.join("openroad/usr/bin/openroad"));
        c.env(
            "LD_LIBRARY_PATH",
            std::env::join_paths(libs).expect("paths have no separator"),
        )
        .env("QT_QPA_PLATFORM", "offscreen")
        .args([
            "-no_init",
            "-no_splash",
            "-threads",
            OPENROAD_THREADS,
            "-exit",
        ]);
        c
    }

    /// The ORFS ASAP7 platform directory.
    pub fn platform(&self) -> PathBuf {
        self.root.join("src/orfs/flow/platforms/asap7")
    }

    /// The PicoRV32 source file.
    pub fn picorv32(&self) -> PathBuf {
        self.root.join("src/picorv32/picorv32.v")
    }

    /// The ASAP7 7.5-track cell Verilog models (RVT, all five groups).
    pub fn cell_models(&self) -> Vec<PathBuf> {
        let dir = self.root.join("src/asap7-verilog");
        [
            "AO_RVT_TT_201020",
            "INVBUF_RVT_TT_201020",
            "OA_RVT_TT_201020",
            "SEQ_RVT_TT_220101",
            "SIMPLE_RVT_TT_201020",
        ]
        .iter()
        .map(|g| dir.join(format!("asap7sc7p5t_{g}.v")))
        .collect()
    }

    /// The tools directory.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

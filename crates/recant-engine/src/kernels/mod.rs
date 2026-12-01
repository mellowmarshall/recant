//! Workload kernels mapped onto the array. Each kernel builds a
//! configuration and the input streams ([`Plan`]), runs it, and reads its
//! results from the output ports; the tests compare them with
//! `recant-workloads`' golden functions. The kernels: [`crc32`], [`chacha`]
//! (quarter round, keystream blocks and encryption), [`fir`], [`fft`] (with its router,
//! `fft_route`), [`gemm`] (with [`requant`], TFLite's requantization, or
//! [`requant_ort`], ONNX Runtime's; [`gemm_clean`] uncomputes it), and the one-output-per-PE [`lanes`]
//! of [`pool`] (max and average pooling), [`qadd`] (ONNX Runtime's
//! residual `Add`) and [`harmonic`] (the IEEE 519 harmonic detector); and
//! [`arx256`], the research-only ARX-256 permutation in CTR mode, issued
//! staggered (`stagger`) for a constant rail load (#1056).

pub mod arx256;
pub mod chacha;
mod chacha_xor;
pub mod crc32;
pub mod fft;
mod fft_route;
pub mod fir;
pub mod gemm;
pub mod gemm_clean;
pub mod harmonic;
pub mod lanes;
pub mod pool;
pub mod qadd;
pub mod requant;
pub mod requant_ort;
mod stagger;

use crate::array::{Fault, State};
use crate::config::{Config, ConfigError};
use crate::controller::Engine;

/// A mapped kernel: the configuration and the words to stream into each
/// edge port before the run.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The configuration.
    pub config: Config,
    /// (port, words) for each input stream.
    pub inputs: Vec<(usize, Vec<u32>)>,
}

/// Why a kernel did not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KernelError {
    /// The parameters are outside what the mapping supports.
    Map(String),
    /// The array refused the configuration.
    Config(ConfigError),
    /// A cycle faulted.
    Fault(Fault),
}

/// A finished forward run.
#[derive(Clone, Debug)]
pub struct Run {
    /// The engine after the run (outputs still in the port FIFOs).
    pub engine: Engine,
    /// The state after configuration and input streaming, before cycle 0.
    pub initial: State,
}

impl Plan {
    /// A configured engine with the inputs streamed in.
    pub fn engine(&self) -> Result<Engine, KernelError> {
        let mut e = Engine::new();
        e.configure(self.config.clone())
            .map_err(KernelError::Config)?;
        for (port, words) in &self.inputs {
            e.push(*port, words);
        }
        Ok(e)
    }

    /// Run the whole configuration forward.
    pub fn execute(&self) -> Result<Run, KernelError> {
        let mut engine = self.engine()?;
        let initial = engine.state().clone();
        engine.run_all().map_err(KernelError::Fault)?;
        Ok(Run { engine, initial })
    }
}

/// A word holding a sign-extended `i16`.
pub fn word16(v: i16) -> u32 {
    i32::from(v) as u32
}

/// A word holding a sign-extended `i8`.
pub fn word8(v: i8) -> u32 {
    i32::from(v) as u32
}

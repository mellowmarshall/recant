//! App 2's EKF on Recant-Core (#46, #2022): the first step of Baseline
//! A's `ekf_q16` run (`EkfQ16::predict` then `EkfQ16::update`) as the
//! zero-erasure `std/ekf_q16.rc` (`spec/lang/examples/scoped/ekf_q16.rc`)
//! on the core model. App 2 scales it by [`crate::apps_auv::EKF_STEPS`]
//! for the run.
//!
//! **The run.** One program ([`DRIVER`]) imports the module and runs one
//! step: the prediction from the prior into zero words, then the update of
//! that prediction with the step's measurement into zero words. The prior,
//! the model and the measurement are the firmware's (`recant-baseline`'s
//! `suite::control::ekf_q16`): the target moves first, then
//! `cordic::vector` from the beacon gives the measurement. The step runs
//! in lockstep with the emulator there and back
//! ([`crate::core_lockstep::counted`]); its outputs must be the native
//! `EkfQ16` step's, every input must be kept, and its backward run from
//! the forward end must give back its start store. [`run`] refuses any
//! other result.

use std::path::Path;

use recant_core_model::timing::Timing;
use recant_mir::wf;
use recant_syntax::contracts::{ParseFileOptions, parse_file_configured};
use recant_workloads::cordic::vector;
use recant_workloads::ekf_q16::{EkfQ16, RangeBearingQ16};
use recant_workloads::qmatrix::{Fmt, QMat};

use crate::apps_auv::on_core;
use crate::core_lockstep::{self, Counted};

/// One step's program: `ekf_q16_predict` from `x`, `p` into `mx`, `mp`,
/// then `ekf_q16_update` from those into `nx`, `np`.
pub const DRIVER: &str = "edition \"2027\"
import \"ekf_q16.rc\" as lib
x: [i32; 4]
p: [i64; 16]
f: [i32; 16]
q: [i64; 16]
r: [i64; 4]
b: [i32; 2]
z: [i32; 2]
mx: [i32; 4]
mp: [i64; 16]
nx: [i32; 4]
np: [i64; 16]
st: [u32; 3]
fn main() {
  cant lib::ekf_q16_predict(&mut mx, &mut mp, &x, &p, &f, &q, &mut st[0])
  cant lib::ekf_q16_update(&mut nx, &mut np, &mx, &mp, &r, &b, &z, &mut st[1], &mut st[2])
}
";

/// The module's source, which [`DRIVER`] imports.
const MODULE: &str = include_str!("../../../spec/lang/examples/scoped/ekf_q16.rc");

/// The data memory of [`DRIVER`]: its arrays, in words.
const MSIZE: usize = 4 + 32 + 16 + 32 + 8 + 2 + 2 + 4 + 32 + 4 + 32 + 3;

/// The step limit of each leg of a step.
const LIMIT: u64 = 4_000_000;

/// 1.0 in Q16.16 and in Q32.32.
const ONE: i64 = 1 << 16;
const ONE_Q32: i64 = 1 << 32;

/// The firmware's target start, prior mean and prior variances.
pub const TRUTH: [i32; 4] = [20 << 16, 10 << 16, 1 << 16, -(1 << 15)];
/// See [`TRUTH`].
pub const PRIOR: [i32; 4] = [18 << 16, 12 << 16, 0, 0];
/// See [`TRUTH`].
pub const PRIOR_VAR: [i64; 4] = [4 << 32, 4 << 32, 1 << 32, 1 << 32];

/// One EKF step on the core.
#[derive(Clone, Debug)]
pub struct EkfStep {
    /// The step's run on the core.
    pub core: Counted,
    /// The state after the step.
    pub x: [i32; 4],
}

fn mat(fmt: Fmt, n: usize, v: &[i64]) -> Result<QMat, String> {
    let rows: Vec<&[i64]> = v.chunks(n).collect();
    QMat::from_rows(fmt, &rows).map_err(|e| e.to_string())
}

fn diag(d: [i64; 4]) -> [i64; 16] {
    std::array::from_fn(|k| if k % 5 == 0 { d[k / 5] } else { 0 })
}

/// The firmware's model: constant velocity with a 1 s step, process noise
/// 0.01 on every state, range variance 0.25 m² and bearing variance
/// 10⁻⁴ rad², beacon at the origin.
pub fn model() -> Result<RangeBearingQ16, String> {
    let f = [ONE, 0, ONE, 0, 0, ONE, 0, ONE, 0, 0, ONE, 0, 0, 0, 0, ONE];
    Ok(RangeBearingQ16 {
        f: mat(Fmt::Q16, 4, &f)?,
        q: mat(Fmt::Q32, 4, &diag([ONE_Q32 / 100; 4]))?,
        r: mat(Fmt::Q32, 2, &[ONE_Q32 / 4, 0, 0, ONE_Q32 / 10_000])?,
        beacon: [0, 0],
    })
}

fn words32(v: &[i32]) -> Vec<u32> {
    v.iter().map(|&a| a as u32).collect()
}

fn words64(v: &[i64]) -> Vec<u32> {
    v.iter()
        .flat_map(|&a| [a as u32, (a >> 32) as u32])
        .collect()
}

/// [`DRIVER`] compiled, its import read from [`MODULE`], and its store's
/// variables.
fn compile() -> Result<(recant_backend::Compiled, usize), String> {
    let at = |e: String| format!("ekf_q16.rc driver: {e}");
    let lib = Path::new("/std/ekf_q16.rc");
    let read = |p: &Path| {
        if p == lib {
            Ok(MODULE.to_owned())
        } else {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    };
    let virt = |p: &Path| p == lib;
    let opts = ParseFileOptions {
        read: &read,
        has_virtual: Some(&virt),
        manifest: Some(None),
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let p = parse_file_configured(Path::new("/std/ekf_q16_app2.rc"), DRIVER, &opts)
        .map_err(|e| at(format!("{:?}", e.diagnostics)))?
        .contracted
        .program;
    let m = recant_mir::lower::lower(&p).map_err(|d| at(format!("{d:?}")))?;
    let c = wf::check(&m).map_err(|d| at(format!("{d:?}")))?;
    let vars = c.module().vars.len();
    let b = recant_backend::compile_mem(&c, MSIZE as u32).map_err(|e| at(e.to_string()))?;
    Ok((b, vars))
}

/// The first step of Baseline A's EKF on the core of shape `t`, checked
/// against the native step (module docs).
pub fn run(t: Timing) -> Result<EkfStep, String> {
    let what = |e: String| format!("EKF step: {e}");
    let (c, vars) = compile()?;
    let m = model()?;
    let mut native = EkfQ16::new(PRIOR.to_vec(), mat(Fmt::Q32, 4, &diag(PRIOR_VAR))?);
    let truth = [TRUTH[0] + TRUTH[2], TRUTH[1] + TRUTH[3]];
    let v = vector(truth[0] - m.beacon[0], truth[1] - m.beacon[1]);
    let z = [v.magnitude as i32, v.angle];
    let mut inputs = words32(&native.x);
    inputs.extend(words64(native.p.as_slice()));
    inputs.extend(words32(
        &m.f.as_slice().iter().map(|&a| a as i32).collect::<Vec<_>>(),
    ));
    inputs.extend(words64(m.q.as_slice()));
    inputs.extend(words64(m.r.as_slice()));
    inputs.extend(words32(&m.beacon));
    inputs.extend(words32(&z));
    let mut store = vec![0; vars];
    store.extend(&inputs);
    store.resize(vars + MSIZE, 0);
    let (core, end) =
        on_core(&c, &store, LIMIT, |mc| core_lockstep::counted(mc, t, LIMIT)).map_err(what)?;
    native.predict(&m).map_err(|e| what(e.to_string()))?;
    let mut want = inputs;
    want.extend(words32(&native.x));
    want.extend(words64(native.p.as_slice()));
    let u = native.update(&m, &z).map_err(|e| what(e.to_string()))?;
    if !u.bearing_used {
        return Err(what("the native update did not use the bearing".into()));
    }
    want.extend(words32(&native.x));
    want.extend(words64(native.p.as_slice()));
    want.extend([0, 0, 2]);
    if end[vars..] != want[..] {
        return Err(what("the core's end store is not the native step's".into()));
    }
    if core.erased != 0 {
        return Err(what(format!("{} words erased", core.erased)));
    }
    let x = native.x[..]
        .try_into()
        .map_err(|_| what("4 states".into()))?;
    Ok(EkfStep { core, x })
}

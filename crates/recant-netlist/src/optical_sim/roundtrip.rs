//! Coherent and fresh-basis inversion of the same forward simulation.

use super::{
    AMP_TOL, ClementsMesh, Complex64, OpticalState, simulate_forward_state, simulate_reverse,
    simulate_reverse_state,
};

/// Run forward and conjugate-transpose verification, returning `(forward_words, max_amp_err)`.
pub fn verify_roundtrip(mesh: &ClementsMesh, store: &[u32]) -> Result<(Vec<u32>, f64), String> {
    let trace = simulate_roundtrip(mesh, store)?;
    if trace.coherent != store {
        return Err(format!(
            "{store:?}: coherent reverse optical output {:?} != start {store:?}",
            trace.coherent
        ));
    }
    if trace.basis != store {
        return Err(format!(
            "{store:?}: basis reverse optical output {:?} != start {store:?}",
            trace.basis
        ));
    }
    Ok((trace.forward, trace.amp_err))
}

pub(crate) struct Roundtrip {
    pub(crate) forward: Vec<u32>,
    pub(crate) coherent: Vec<u32>,
    pub(crate) basis: Vec<u32>,
    pub(crate) amp_err: f64,
    pub(crate) fidelity: f64,
}

pub(crate) fn simulate_roundtrip(mesh: &ClementsMesh, store: &[u32]) -> Result<Roundtrip, String> {
    let start_state = OpticalState::encode_store(mesh, store)?;
    let mid_state = simulate_forward_state(mesh, &start_state)?;
    let mid_words = mid_state.decode_store(mesh)?;
    let back_coherent = simulate_reverse_state(mesh, &mid_state)?;
    let amp_err = start_state.max_amplitude_diff(&back_coherent);
    if !amp_err.is_finite() || amp_err > AMP_TOL {
        return Err(format!(
            "{store:?}: conjugate-transpose unitary error {amp_err:.3e} exceeds {AMP_TOL:.1e}"
        ));
    }
    Ok(Roundtrip {
        coherent: back_coherent.decode_store(mesh)?,
        basis: simulate_reverse(mesh, &mid_words)?,
        forward: mid_words,
        amp_err,
        fidelity: fidelity(&start_state, &back_coherent),
    })
}

/// Normalized squared field overlap. The empty mesh is the identity.
fn fidelity(start: &OpticalState, back: &OpticalState) -> f64 {
    if start.amps.is_empty() {
        return 1.0;
    }
    let overlap = start
        .amps
        .iter()
        .zip(&back.amps)
        .fold(Complex64::ZERO, |sum, (a, b)| sum + a.conj() * *b);
    (overlap.norm_sq() / (start.total_power() * back.total_power())).clamp(0.0, 1.0)
}

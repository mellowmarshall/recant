#![doc = "Unitary dual-rail photonic simulator for Clements rectangular MZI meshes (forward and conjugate-transpose reverse)."]

use std::ops::{Add, Mul, Sub};

use recant_mir::ir::{Dir, Module};

use crate::kernels::{checked, interpret};
use crate::netlist::Netlist;
use crate::optical::{ClementsMesh, MziCell};

const BASIS_TOL: f64 = 1e-6;
const AMP_TOL: f64 = 1e-9;

#[doc = "Double-precision complex optical field amplitude."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex64 {
    #[doc = "Real part."]
    pub re: f64,
    #[doc = "Imaginary part."]
    pub im: f64,
}

impl Complex64 {
    #[doc = "Zero optical field amplitude."]
    pub const ZERO: Self = Self { re: 0.0, im: 0.0 };

    #[doc = "Unit real optical field amplitude."]
    pub const ONE: Self = Self { re: 1.0, im: 0.0 };

    #[doc = "Construct `re + i * im`."]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[doc = "Unit complex phase factor `exp(i * angle)`."]
    pub fn exp_i(angle: f64) -> Self {
        Self {
            re: angle.cos(),
            im: angle.sin(),
        }
    }

    #[doc = "Real scalar multiplication."]
    pub fn scale(self, k: f64) -> Self {
        Self {
            re: self.re * k,
            im: self.im * k,
        }
    }

    #[doc = "Complex conjugate."]
    pub fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    #[doc = "Optical intensity `|z|^2`."]
    pub fn norm_sq(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    #[doc = "Euclidean distance `|self - other|`."]
    pub fn dist(self, other: Self) -> f64 {
        (self - other).norm_sq().sqrt()
    }
}

impl Add for Complex64 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self {
            re: self.re + rhs.re,
            im: self.im + rhs.im,
        }
    }
}

impl Sub for Complex64 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self {
            re: self.re - rhs.re,
            im: self.im - rhs.im,
        }
    }
}

impl Mul for Complex64 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self {
            re: self.re * rhs.re - self.im * rhs.im,
            im: self.re * rhs.im + self.im * rhs.re,
        }
    }
}

#[doc = "Apply the forward Clements 2x2 MZI unitary `T(theta, phi)` to mode amplitudes `(a, b)`."]
pub fn mzi_forward(a: Complex64, b: Complex64, theta: f64, phi: f64) -> (Complex64, Complex64) {
    let half = 0.5 * theta;
    let c = half.cos();
    let s = half.sin();
    let ea = Complex64::exp_i(phi) * a;
    let out_a = ea.scale(c) - b.scale(s);
    let out_b = ea.scale(s) + b.scale(c);
    (out_a, out_b)
}

#[doc = "Apply the conjugate-transpose Clements 2x2 MZI unitary `T^dagger(theta, phi)` to `(a, b)`."]
pub fn mzi_reverse(a: Complex64, b: Complex64, theta: f64, phi: f64) -> (Complex64, Complex64) {
    let half = 0.5 * theta;
    let c = half.cos();
    let s = half.sin();
    let e_conj = Complex64::exp_i(-phi);
    let out_a = e_conj * (a.scale(c) + b.scale(s));
    let out_b = b.scale(c) - a.scale(s);
    (out_a, out_b)
}

#[doc = "Dual-rail complex optical amplitude state across all waveguides of a Clements mesh."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalState {
    #[doc = "Complex optical field amplitude for each waveguide rail `0..2*total_bits`."]
    pub amps: Vec<Complex64>,
    #[doc = "Number of dual-rail logical bits represented."]
    pub total_bits: usize,
}

impl OpticalState {
    #[doc = "Encode store words `store` into dual-rail basis photons, checking width and `--zero` ancillas."]
    pub fn encode_store(mesh: &ClementsMesh, store: &[u32]) -> Result<Self, String> {
        if store.len() != mesh.vars.len() {
            return Err(format!(
                "optical store length {} does not match {} declared variables",
                store.len(),
                mesh.vars.len()
            ));
        }
        let mask = mesh.mask();
        for (idx, &word) in store.iter().enumerate() {
            if word & !mask != 0 {
                return Err(format!(
                    "variable {} value {word:#x} exceeds {} bits",
                    mesh.vars[idx], mesh.width
                ));
            }
            if mesh.zero_vars.contains(&idx) && word != 0 {
                return Err(format!(
                    "ancilla variable {} does not start at 0 (got {word})",
                    mesh.vars[idx]
                ));
            }
        }
        Self::encode_store_raw(mesh, store)
    }

    #[doc = "Encode store words `store` into dual-rail photons without enforcing initial `--zero` constraints."]
    pub fn encode_store_raw(mesh: &ClementsMesh, store: &[u32]) -> Result<Self, String> {
        if store.len() != mesh.vars.len() {
            return Err(format!(
                "optical store length {} does not match {} declared variables",
                store.len(),
                mesh.vars.len()
            ));
        }
        let mask = mesh.mask();
        let mut amps = vec![Complex64::ZERO; 2 * mesh.total_bits];
        for (v, &word) in store.iter().enumerate() {
            if word & !mask != 0 {
                return Err(format!(
                    "variable {} value {word:#x} exceeds {} bits",
                    mesh.vars[v], mesh.width
                ));
            }
            for b in 0..mesh.width {
                let bit = v * mesh.width + b;
                let rail = if (word >> b) & 1 == 1 {
                    2 * bit + 1
                } else {
                    2 * bit
                };
                amps[rail] = Complex64::ONE;
            }
        }
        for bit in mesh.store_bits..mesh.total_bits {
            amps[2 * bit] = Complex64::ONE;
        }
        Ok(Self {
            amps,
            total_bits: mesh.total_bits,
        })
    }

    #[doc = "Decode a single dual-rail bit, returning an error if photon power is split across rails."]
    pub fn read_basis_bit(&self, bit: usize) -> Result<bool, String> {
        let p0 = self.amps[2 * bit].norm_sq();
        let p1 = self.amps[2 * bit + 1].norm_sq();
        if (p0 - 1.0).abs() <= BASIS_TOL && p1 <= BASIS_TOL {
            Ok(false)
        } else if (p1 - 1.0).abs() <= BASIS_TOL && p0 <= BASIS_TOL {
            Ok(true)
        } else {
            Err(format!(
                "optical bit {bit} is not in a clean dual-rail basis state (p0={p0:.6}, p1={p1:.6})"
            ))
        }
    }

    #[doc = "Total optical power across all waveguides."]
    pub fn total_power(&self) -> f64 {
        self.amps.iter().map(|z| z.norm_sq()).sum()
    }

    #[doc = "Decode store words while verifying photon conservation and exact zero on all scratch ancillas."]
    pub fn decode_store(&self, mesh: &ClementsMesh) -> Result<Vec<u32>, String> {
        let want_power = mesh.total_bits as f64;
        let power = self.total_power();
        if !power.is_finite() || (power - want_power).abs() > BASIS_TOL * want_power.max(1.0) {
            return Err(format!(
                "optical power conservation violated: got {power:.6}, expected {want_power:.6}"
            ));
        }
        for bit in mesh.store_bits..mesh.total_bits {
            if self.read_basis_bit(bit)? {
                return Err(format!(
                    "non-zero garbage on internal scratch ancilla bit {bit}"
                ));
            }
        }
        let mut out = vec![0u32; mesh.vars.len()];
        for (v, word) in out.iter_mut().enumerate() {
            for b in 0..mesh.width {
                let bit = v * mesh.width + b;
                if self.read_basis_bit(bit)? {
                    *word |= 1u32 << b;
                }
            }
        }
        Ok(out)
    }

    #[doc = "Maximum complex amplitude difference against another optical state."]
    pub fn max_amplitude_diff(&self, other: &Self) -> f64 {
        self.amps
            .iter()
            .zip(&other.amps)
            .map(|(a, b)| a.dist(*b))
            .fold(0.0_f64, nan_propagating_max)
    }
}

fn nan_propagating_max(acc: f64, val: f64) -> f64 {
    if acc.is_nan() || val.is_nan() {
        f64::NAN
    } else {
        acc.max(val)
    }
}

fn eval_controls(state: &OpticalState, mzis: &[MziCell]) -> Result<Vec<bool>, String> {
    let mut active = Vec::with_capacity(mzis.len());
    for mzi in mzis {
        match mzi.control {
            None => active.push(true),
            Some(c) => active.push(state.read_basis_bit(c)?),
        }
    }
    Ok(active)
}

#[doc = "Propagate an optical state forward through every column of `mesh`."]
pub fn simulate_forward_state(
    mesh: &ClementsMesh,
    input: &OpticalState,
) -> Result<OpticalState, String> {
    if input.amps.len() != 2 * mesh.total_bits {
        return Err("optical state waveguide count does not match mesh".into());
    }
    let mut state = input.clone();
    for col in &mesh.columns {
        let active = eval_controls(&state, &col.mzis)?;
        for (mzi, is_on) in col.mzis.iter().zip(active) {
            let (theta, phi) = if is_on {
                (mzi.theta, mzi.phi)
            } else {
                (0.0, 0.0)
            };
            let (out_a, out_b) =
                mzi_forward(state.amps[mzi.rail_a], state.amps[mzi.rail_b], theta, phi);
            state.amps[mzi.rail_a] = out_a;
            state.amps[mzi.rail_b] = out_b;
        }
        for abs in &col.absorbers {
            state.amps[2 * abs.bit] = Complex64::ONE;
            state.amps[2 * abs.bit + 1] = Complex64::ZERO;
        }
    }
    Ok(state)
}

#[doc = "Propagate an optical state backward through `mesh` using the exact conjugate-transpose `U^dagger`."]
pub fn simulate_reverse_state(
    mesh: &ClementsMesh,
    input: &OpticalState,
) -> Result<OpticalState, String> {
    if mesh.metrics.oeo_absorptions > 0 {
        return Err(
            "optical mesh contains O-E-O absorption (burn) and cannot be reversed unitarily".into(),
        );
    }
    if input.amps.len() != 2 * mesh.total_bits {
        return Err("optical state waveguide count does not match mesh".into());
    }
    let mut state = input.clone();
    for col in mesh.columns.iter().rev() {
        let active = eval_controls(&state, &col.mzis)?;
        for (mzi, is_on) in col.mzis.iter().zip(active) {
            let (theta, phi) = if is_on {
                (mzi.theta, mzi.phi)
            } else {
                (0.0, 0.0)
            };
            let (out_a, out_b) =
                mzi_reverse(state.amps[mzi.rail_a], state.amps[mzi.rail_b], theta, phi);
            state.amps[mzi.rail_a] = out_a;
            state.amps[mzi.rail_b] = out_b;
        }
    }
    Ok(state)
}

#[doc = "Run forward photonic simulation from classical store words and return output store words."]
pub fn simulate_forward(mesh: &ClementsMesh, store: &[u32]) -> Result<Vec<u32>, String> {
    let st = OpticalState::encode_store(mesh, store)?;
    let mid = simulate_forward_state(mesh, &st)?;
    mid.decode_store(mesh)
}

#[doc = "Run conjugate-transpose reverse photonic simulation from output store words."]
pub fn simulate_reverse(mesh: &ClementsMesh, store: &[u32]) -> Result<Vec<u32>, String> {
    let st = OpticalState::encode_store_raw(mesh, store)?;
    let back = simulate_reverse_state(mesh, &st)?;
    back.decode_store(mesh)
}

#[doc = "Run full forward + conjugate-transpose round-trip verification, returning `(forward_words, max_amp_err)`."]
pub fn verify_roundtrip(mesh: &ClementsMesh, store: &[u32]) -> Result<(Vec<u32>, f64), String> {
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
    let back_words = back_coherent.decode_store(mesh)?;
    if back_words != store {
        return Err(format!(
            "{store:?}: coherent reverse optical output {back_words:?} != start {store:?}"
        ));
    }
    let fresh_back = simulate_reverse(mesh, &mid_words)?;
    if fresh_back != store {
        return Err(format!(
            "{store:?}: basis reverse optical output {fresh_back:?} != start {store:?}"
        ));
    }
    Ok((mid_words, amp_err))
}

fn verify_one_against_module(
    mesh: &ClementsMesh,
    c: &recant_mir::wf::Checked<'_>,
    mask: u32,
    x: &[u32],
) -> Result<(Vec<u32>, f64), String> {
    let want_fwd: Vec<u32> = interpret(c, Dir::Forward, x)?
        .into_iter()
        .map(|w| w & mask)
        .collect();
    if mesh.metrics.oeo_absorptions == 0 {
        let (got_fwd, amp_err) = verify_roundtrip(mesh, x)?;
        if got_fwd != want_fwd {
            return Err(format!(
                "{x:?}: optical forward {got_fwd:?} != R-MIR {want_fwd:?}"
            ));
        }
        let want_back = interpret(c, Dir::Backward, &want_fwd)?;
        let want_back_masked: Vec<u32> = want_back.into_iter().map(|w| w & mask).collect();
        if want_back_masked != x {
            return Err(format!(
                "{x:?}: R-MIR backward {want_back_masked:?} != start {x:?}"
            ));
        }
        Ok((got_fwd, amp_err))
    } else {
        let got_fwd = simulate_forward(mesh, x)?;
        if got_fwd != want_fwd {
            return Err(format!(
                "{x:?}: optical forward {got_fwd:?} != R-MIR {want_fwd:?}"
            ));
        }
        Ok((got_fwd, 0.0))
    }
}

#[doc = "Verify optical mesh forward (and reverse when burn-free) outputs against the R-MIR interpreter."]
pub fn verify_against_module(
    mesh: &ClementsMesh,
    m: &Module,
    vectors: &[Vec<u32>],
) -> Result<f64, String> {
    let c = checked(m)?;
    let mask = mesh.mask();
    let mut max_err = 0.0_f64;
    for x in vectors {
        let (_, amp_err) = verify_one_against_module(mesh, &c, mask, x)?;
        max_err = nan_propagating_max(max_err, amp_err);
    }
    Ok(max_err)
}

pub(crate) fn verify_cases_against_module(
    mesh: &ClementsMesh,
    m: &Module,
    cases: &[(Vec<u32>, Vec<u32>)],
    mut on_mismatch: impl FnMut(&[u32], &[u32], &[u32]) -> String,
) -> Result<f64, String> {
    let c = checked(m)?;
    let mask = mesh.mask();
    let mut max_err = 0.0_f64;
    for (start, want) in cases {
        let (got, amp_err) = verify_one_against_module(mesh, &c, mask, start)?;
        let masked: Vec<u32> = want.iter().map(|w| w & mask).collect();
        if got != masked {
            return Err(on_mismatch(start, &got, &masked));
        }
        max_err = nan_propagating_max(max_err, amp_err);
    }
    Ok(max_err)
}

#[doc = "Verify optical mesh forward and reverse outputs against both `Netlist` gate evaluation and R-MIR."]
pub fn verify_against_netlist(
    mesh: &ClementsMesh,
    net: &Netlist,
    m: &Module,
    vectors: &[Vec<u32>],
) -> Result<f64, String> {
    if !mesh.is_zero_garbage() {
        return Err("netlist parity check requires a zero-garbage reversible optical mesh".into());
    }
    let c = checked(m)?;
    let mask = mesh.mask();
    let mut max_err = 0.0_f64;
    let mut vals = Vec::new();
    for x in vectors {
        let (opt_mid, amp_err) = verify_one_against_module(mesh, &c, mask, x)?;
        max_err = nan_propagating_max(max_err, amp_err);
        net.graph.eval_into(|v, i| (x[v] >> i) & 1 == 1, &mut vals);
        let net_mid = net.words(&net.mid, &vals);
        let net_end = net.words(&net.end, &vals);
        if opt_mid != net_mid {
            return Err(format!(
                "{x:?}: optical forward {opt_mid:?} != netlist mid {net_mid:?}"
            ));
        }
        if x.as_slice() != net_end.as_slice() {
            return Err(format!(
                "{x:?}: optical reverse {x:?} != netlist end {net_end:?}"
            ));
        }
    }
    Ok(max_err)
}

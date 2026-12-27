use super::{K_EV, N_ID, VTH_V, positive};

/// [I] UNCALIBRATED mission and activation energies. The electrical stress
/// duty applies to the devices. Black's law uses sustained current density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mission {
    /// Exposure in years.
    pub mission_years: f64,
    /// Fraction of time under electrical stress.
    pub duty: f64,
    /// NBTI activation energy in eV.
    pub nbti_ev: f64,
    /// HCI activation energy in eV.
    pub hci_ev: f64,
    /// Copper electromigration activation energy in eV.
    pub em_ev: f64,
}

impl Default for Mission {
    fn default() -> Self {
        Self {
            mission_years: 10.0,
            duty: 0.5,
            nbti_ev: 0.12,
            hci_ev: 0.18,
            em_ev: 0.80,
        }
    }
}

impl Mission {
    /// Reject invalid stress even when no corner passes initial signoff.
    pub fn validate(self) -> Result<(), String> {
        positive(self.mission_years, "mission years")?;
        for ev in [self.nbti_ev, self.hci_ev, self.em_ev] {
            positive(ev, "activation energy")?;
        }
        if !(0.0..=1.0).contains(&self.duty) {
            return Err("duty outside [0, 1]".into());
        }
        Ok(())
    }
}

/// Exact integral for the simulator's backward Euler trajectory. Each
/// (duration in seconds, right endpoint in K) holds over one accepted step.
/// With b = Ea/k_B, T_eff = -b / ln(Σ dt exp(-b/T) / Σ dt).
/// Factor out the hottest rate before summing to retain cold samples when
/// all unscaled rates would underflow. Time zero has no duration.
pub fn effective_temperature_k(history: &[(f64, f64)], ea_ev: f64) -> Result<f64, String> {
    let b = positive(positive(ea_ev, "activation energy")? / K_EV, "Ea/k")?;
    let mut low = f64::INFINITY;
    let mut high = 0.0_f64;
    let mut duration = 0.0;
    let mut lost = 0.0;
    for &(dt, t) in history {
        let add = positive(dt, "step duration")? - lost;
        let next = duration + add;
        lost = (next - duration) - add;
        duration = next;
        positive(t, "temperature")?;
        low = low.min(t);
        high = high.max(t);
    }
    positive(duration, "trajectory duration")?;
    if low == high {
        return Ok(low);
    }
    let mut integral = 0.0;
    let mut lost = 0.0;
    for &(dt, t) in history {
        let term = dt * ((b / high) * ((t - high) / t)).exp() - lost;
        let next = integral + term;
        lost = (next - integral) - term;
        integral = next;
    }
    let log_rate = (integral / duration).ln() - b / high;
    Ok(positive(-b / log_rate, "effective temperature")?.clamp(low, high))
}

/// [I] UNCALIBRATED local threshold shifts and EOL/BOL ratios.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aging {
    /// Equivalent temperature for NBTI in K.
    pub nbti_k: f64,
    /// Equivalent temperature for HCI in K.
    pub hci_k: f64,
    /// Reaction-diffusion threshold shift in V.
    pub nbti_v: f64,
    /// Hot carrier threshold shift in V.
    pub hci_v: f64,
    /// Ratio of channel resistances at fixed gate drive.
    pub r_on_ratio: f64,
    /// Ratio of reference leakage powers.
    pub leakage_ratio: f64,
}

impl Aging {
    /// Combined threshold increase in V.
    pub fn delta_vth_v(self) -> f64 {
        self.nbti_v + self.hci_v
    }
}

/// [I] UNCALIBRATED repeated mission profile. With t in years and duty d,
/// ΔV = A t^n exp(-Ea/(k_B T_eff)) d^m. (A,n,m) = (2 V,1/6,1/2)
/// for NBTI and (5 V,1/2,1) for HCI. At fixed drive R_on ∝ 1/(Vdd-Vth).
/// At the reference junction temperature, I_off ∝ exp(-Vth/(n_id k_B T/q)).
pub fn age(
    history: &[(f64, f64)],
    mission: Mission,
    vdd_v: f64,
    reference_k: f64,
) -> Result<Aging, String> {
    mission.validate()?;
    positive(reference_k, "leakage reference temperature")?;
    let nbti_k = effective_temperature_k(history, mission.nbti_ev)?;
    let hci_k = effective_temperature_k(history, mission.hci_ev)?;
    let years = mission.mission_years;
    let nbti_v = 2.0
        * years.powf(1.0 / 6.0)
        * (-mission.nbti_ev / (K_EV * nbti_k)).exp()
        * mission.duty.sqrt();
    let hci_v = 5.0 * years.sqrt() * (-mission.hci_ev / (K_EV * hci_k)).exp() * mission.duty;
    let shift = nbti_v + hci_v;
    let overdrive = positive(vdd_v - VTH_V, "gate overdrive")?;
    let resistance = overdrive / positive(overdrive - shift, "aged overdrive")?;
    let leakage = (-shift / (N_ID * K_EV * reference_k)).exp();
    Ok(Aging {
        nbti_k,
        hci_k,
        nbti_v,
        hci_v,
        r_on_ratio: positive(resistance, "on-resistance ratio")?,
        leakage_ratio: positive(leakage, "leakage ratio")?,
    })
}

/// [I] UNCALIBRATED Black's equation in years. With J in MA/cm²,
/// MTTF = A_em J^(-n_em) exp(Ea/(k_B T_eff)), n_em = 2,
/// A_em = 2e-11 years (MA/cm²)². This mean is a screening limit,
/// independent of any survival distribution.
pub fn mttf_years(t_eff_k: f64, ea_ev: f64, j_ma_cm2: f64) -> Result<f64, String> {
    positive(t_eff_k, "EM temperature")?;
    positive(ea_ev, "EM activation energy")?;
    positive(j_ma_cm2, "current density")?;
    let lifetime = 2e-11 * j_ma_cm2.powi(-2) * (ea_ev / (K_EV * t_eff_k)).exp();
    positive(lifetime, "EM lifetime")
}

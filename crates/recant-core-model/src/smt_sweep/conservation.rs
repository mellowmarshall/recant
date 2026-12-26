//! Exact integer attojoule resonant tank conservation and recovery efficiency
//! verification for multi-thread barrel sweeps.

use crate::tank::TankBalance;

fn verify_leg_conservation(
    start: TankBalance,
    end: TankBalance,
    label: &str,
) -> Result<(u128, u128, u128, i128), String> {
    if end.cycle < start.cycle {
        return Err(format!("{label}: cycle decreased"));
    }
    let input = end
        .input_aj
        .checked_sub(start.input_aj)
        .ok_or_else(|| format!("{label}: tank input decreased"))?;
    let recovered = end
        .recovered_aj
        .checked_sub(start.recovered_aj)
        .ok_or_else(|| format!("{label}: tank recovered decreased"))?;
    let dissipated = end
        .dissipated_aj
        .checked_sub(start.dissipated_aj)
        .ok_or_else(|| format!("{label}: tank dissipated decreased"))?;
    let stored_delta = i128::from(end.stored_aj) - i128::from(start.stored_aj);
    let lhs = i128::try_from(input).map_err(|_| format!("{label}: input_aj overflow"))?;
    let rhs = i128::try_from(recovered)
        .map_err(|_| format!("{label}: recovered_aj overflow"))?
        .checked_add(
            i128::try_from(dissipated).map_err(|_| format!("{label}: dissipated_aj overflow"))?,
        )
        .and_then(|sum| sum.checked_add(stored_delta))
        .ok_or_else(|| format!("{label}: conservation sum overflow"))?;
    if lhs != rhs {
        return Err(format!(
            "{label}: tank conservation violated (input_aj {lhs} != recovered + dissipated + stored_delta {rhs})"
        ));
    }
    Ok((input, recovered, dissipated, stored_delta))
}

/// Verify exact integer attojoule conservation and zero burns across both legs.
pub(crate) fn verify_tank_conservation(
    open: TankBalance,
    turn: TankBalance,
    close: TankBalance,
) -> Result<(u128, u128, u128, i128), String> {
    if open.burns != 0 || turn.burns != 0 || close.burns != 0 {
        return Err(format!(
            "reversible sweep encountered {} irreversible burns",
            close.burns
        ));
    }
    if turn.dissipated_aj != turn.zero_burn_aj || close.dissipated_aj != close.zero_burn_aj {
        return Err("dissipated heat diverges from zero-burn trace".into());
    }
    verify_leg_conservation(open, turn, "forward leg")?;
    verify_leg_conservation(turn, close, "reverse leg")?;
    let total = verify_leg_conservation(open, close, "combined forward+reverse")?;
    if total.0 == 0 {
        return Err("combined tank input energy must be positive".into());
    }
    Ok(total)
}

/// Compute effective recovery efficiency `recovered / input`, failing closed on
/// zero input or out-of-range ratios.
pub(crate) fn compute_effective_eta(recovered_aj: u128, input_aj: u128) -> Result<f64, String> {
    if input_aj == 0 {
        return Err("tank input_aj must be positive".into());
    }
    if recovered_aj > input_aj {
        return Err(format!(
            "tank recovered_aj ({recovered_aj}) exceeds input_aj ({input_aj})"
        ));
    }
    let eta = recovered_aj as f64 / input_aj as f64;
    if !eta.is_finite() || !(0.0..=1.0).contains(&eta) {
        return Err(format!("non-finite or invalid effective_eta: {eta}"));
    }
    Ok(eta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tank_conservation_and_eta_reject_corrupted_balances() {
        let open = TankBalance::default();
        let turn = TankBalance {
            cycle: 10,
            input_aj: 1_000,
            stored_aj: 100,
            recovered_aj: 800,
            dissipated_aj: 100,
            zero_burn_aj: 100,
            burns: 0,
        };
        let close = TankBalance {
            cycle: 20,
            input_aj: 2_000,
            stored_aj: 100,
            recovered_aj: 1_700,
            dissipated_aj: 200,
            zero_burn_aj: 200,
            burns: 0,
        };
        let (inp, rec, dis, delta) = verify_tank_conservation(open, turn, close).unwrap();
        assert_eq!((inp, rec, dis, delta), (2_000, 1_700, 200, 100));
        assert!((compute_effective_eta(rec, inp).unwrap() - 0.85).abs() < 1e-12);

        let mut bad = close;
        bad.recovered_aj += 1;
        assert!(verify_tank_conservation(open, turn, bad).is_err());

        let mut burned = close;
        burned.burns = 1;
        assert!(verify_tank_conservation(open, turn, burned).is_err());

        assert!(compute_effective_eta(10, 0).is_err());
        assert!(compute_effective_eta(11, 10).is_err());
    }
}

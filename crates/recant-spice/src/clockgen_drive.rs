//! The gate drive of the power-clock generators' switches (issue #105): a
//! tapered chain of inverters of the bench's devices from a 1-fin input
//! to the switch gate, measured alone ([`crate::clockgen_run::chain`]) for
//! its supply energy per gate pulse, leakage and output edge.

use crate::devices::Pair;

/// The fan-out per stage of the gate-driver chain.
pub const CHAIN_FANOUT: f64 = 4.0;

/// The fins of each inverter (NMOS and PMOS alike) of the tapered chain that
/// drives a gate of `fins` fins, from the input (1 fin) to the last stage
/// (a load of [`CHAIN_FANOUT`] times its own 2-device input).
pub fn chain_sizes(fins: u32) -> Vec<u32> {
    let mut n = fins as f64 / (2.0 * CHAIN_FANOUT);
    let mut out = Vec::new();
    while n > 1.0 {
        out.push(n.round() as u32);
        n /= CHAIN_FANOUT;
    }
    out.push(1);
    out.reverse();
    out.dedup();
    out
}

/// The input pulse of [`chain_body`]: rises at `CHAIN_PULSE.0`, falls at
/// `CHAIN_PULSE.1`, run ends at `CHAIN_PULSE.2`, seconds.
pub const CHAIN_PULSE: (f64, f64, f64) = (1e-9, 2e-9, 3e-9);

/// The edge of the chain's ideal input, seconds.
pub const CHAIN_INPUT_EDGE: f64 = 20e-12;

/// A deck body: the chain of [`chain_sizes`] from an ideal input pulse
/// (node `cin0`) driving the gate of one device of `fins` fins (an NMOS with
/// source, drain and body grounded, or a PMOS with them at the chain supply
/// `cdd`, source `Vdrv`), output node `cg`.
pub fn chain_body(pair: &Pair, vdd: f64, fins: u32, pmos: bool) -> String {
    let (t1, t2, _) = CHAIN_PULSE;
    let e = CHAIN_INPUT_EDGE;
    let mut s = format!(
        "Vdrv cdd 0 {vdd}\nVin cin0 0 PWL(0 0 {t1:e} 0 {:e} {vdd} {t2:e} {vdd} {:e} 0)\n",
        t1 + e,
        t2 + e
    );
    let sizes = chain_sizes(fins);
    for (k, &n) in sizes.iter().enumerate() {
        let (i, o) = (
            format!("cin{k}"),
            if k + 1 == sizes.len() {
                "cg".into()
            } else {
                format!("cin{}", k + 1)
            },
        );
        s += &pair
            .nmos
            .with_nfin(n)
            .instance(&format!("cn{k}"), &o, &i, "0", "0");
        s += &pair
            .pmos
            .with_nfin(n)
            .instance(&format!("cp{k}"), &o, &i, "cdd", "cdd");
    }
    s += &if pmos {
        pair.pmos
            .with_nfin(fins)
            .instance("load", "cdd", "cg", "cdd", "cdd")
    } else {
        pair.nmos
            .with_nfin(fins)
            .instance("load", "0", "cg", "0", "0")
    };
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    #[test]
    fn chain() {
        assert_eq!(chain_sizes(100), [1, 3, 13]);
        assert_eq!(chain_sizes(10000), [1, 5, 20, 78, 313, 1250]);
        assert_eq!(chain_sizes(4), [1]);
        let b = chain_body(
            &Pair {
                nmos: Device {
                    model: "nmos_lvt".into(),
                    l: 2e-8,
                    nfin: 1,
                },
                pmos: Device {
                    model: "pmos_lvt".into(),
                    l: 2e-8,
                    nfin: 1,
                },
            },
            0.7,
            100,
            true,
        );
        assert!(b.contains("Ncn2 cg cin2 0 0 nmos_lvt L=2e-8 nfin=13\n"));
        assert!(b.ends_with("Nload cdd cg cdd cdd pmos_lvt L=2e-8 nfin=100\n"));
    }
}

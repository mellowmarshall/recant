#![doc = "Flat reference netlists for the foundry `gf180mcu.lvs` deck."]

use std::fmt::Write;

use crate::r4lal::htree::Plate;
use crate::r4lal::spice_in::FetNet;
use crate::r4lal::tech::Tech;

const SUBSTRATE: &str = "gf180mcu_gnd";
const MIM_MODEL: &str = "mim_single_2p0fF";

#[doc = "How ballast plates connect in a reference netlist."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plates {
    #[doc = "Each plate on its own net, as the unmodified deck extracts it."]
    Isolated,
    #[doc = "Top plates on their clock phase and bottom plates on VSS, as drawn."]
    Tied,
}

const ISOLATED_NOTE: &str = "\
* Reference for the unmodified foundry gf180mcu.lvs deck (5LM, 9K, MIM option B).
* MIM plates are on their own nets here because that deck cannot connect them: it
* removes metal within 1.06 um of FuseTop from metal4_ncap and metal5_ncap, and joins
* the bottom plate only to raw metal4. This reference therefore does NOT prove the
* plate ties. In the layout they are tied to p0..p3 and vss; see the -tied netlist.
";
const TIED_NOTE: &str = "\
* Physically true reference: MIM top plates on p0..p3 and bottom plates on vss.
* It matches only when the deck keeps metal5 over the MIM and connects metal4_ncap
* to mimtm_virtual.
";
const COMMON_NOTE: &str = "\
* NMOS bulk is the deck default substrate net gf180mcu_gnd; run without lvs_sub. The
* deck never joins its substrate layer to substrate taps by geometry.
* The ; after each capacitor stops the deck from replacing its value with 2e-16 F.
";

#[doc = "Emit a flat reference netlist for schematic `net` and the drawn ballast plates."]
pub(crate) fn reference(
    t: &Tech,
    name: &str,
    net: &FetNet,
    plates: &[Plate],
    view: Plates,
) -> String {
    let mut out = String::from(match view {
        Plates::Isolated => ISOLATED_NOTE,
        Plates::Tied => TIED_NOTE,
    });
    out.push_str(COMMON_NOTE);
    let names: Vec<String> = net.nets.iter().map(|n| n.replace('.', "_")).collect();
    let ports: Vec<&str> = net.ports.iter().map(|p| p.0.as_str()).collect();
    let _ = writeln!(out, ".SUBCKT {name} {}", ports.join(" "));
    for (k, f) in net.fets.iter().enumerate() {
        let (model, bulk) = if f.pmos {
            ("pmos_3p3", names[f.b].as_str())
        } else {
            ("nmos_3p3", SUBSTRATE)
        };
        let _ = writeln!(
            out,
            "M{k} {} {} {} {bulk} {model} L={}u W={}u",
            names[f.d],
            names[f.g],
            names[f.s],
            f.l_nm as f64 * 1e-3,
            f.w_nm as f64 * 1e-3
        );
    }
    for p in plates {
        let (top, bottom) = match view {
            Plates::Isolated => (
                format!("mim{}_top_p{}", p.spine, p.phase),
                format!("mim{}_bottom", p.spine),
            ),
            Plates::Tied => (format!("p{}", p.phase), "vss".to_string()),
        };
        let farads = t.um2(p.width * p.height) * t.rules.mim_cap_ff_per_um2 * 1e-15;
        let _ = writeln!(
            out,
            "Cmim{}_p{} {top} {bottom} {MIM_MODEL} w={:.3}u l={:.3}u c={farads:.6e} ;",
            p.spine,
            p.phase,
            t.rules.um(p.width),
            t.rules.um(p.height)
        );
    }
    let _ = writeln!(out, ".ENDS {name}");
    out
}

//! Delay and leakage decks for a single-input, single-output inverting cell.

use std::path::PathBuf;

/// `gmin` for every deck, siemens. BSIM-CMG adds `gmin` across its junctions
/// (`$simparam("gmin")`), and ngspice's default of 1e-12 S adds about
/// `gmin × Vdd` (0.5 pW) to an off device's leakage, a few percent of the
/// smallest ASAP7 leakages (RVT, FF, 0 °C). A value this small removes that
/// numerical current; the `.nodeset` and the rail checks guard the operating
/// point.
pub const GMIN: f64 = 1e-18;

/// Where the simulator, the compiled model and the model cards are.
#[derive(Debug, Clone, PartialEq)]
pub struct Tools {
    /// The ngspice executable.
    pub ngspice: PathBuf,
    /// ngspice's library directory (`share/ngspice`, holding `scripts/spinit`),
    /// passed as `SPICE_LIB_DIR` so no host initialization file is used.
    pub lib_dir: PathBuf,
    /// The OSDI file of BSIM-CMG (`bsimcmg.osdi`).
    pub osdi: PathBuf,
    /// The converted model card library.
    pub models: PathBuf,
}

/// A cell under test: its converted netlist and how to instantiate it.
#[derive(Debug, Clone, PartialEq)]
pub struct Dut {
    /// The subcircuit text (see [`crate::pex::extract`]).
    pub netlist: String,
    /// The subcircuit name.
    pub name: String,
    /// Its ports in subcircuit order, using the node names `0`, `vdd`, `a`
    /// (input) and `y` (output), e.g. `["0", "vdd", "a", "y"]`.
    pub ports: Vec<String>,
}

/// Supply, temperature and the library's measurement thresholds (fractions
/// of the supply).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conditions {
    /// Supply voltage, volts.
    pub vdd: f64,
    /// Temperature, °C.
    pub temp: f64,
    /// Delay threshold (input and output), e.g. 0.5.
    pub delay: f64,
    /// Lower slew threshold, e.g. 0.1.
    pub slew_lo: f64,
    /// Upper slew threshold, e.g. 0.9.
    pub slew_hi: f64,
}

/// One input edge: `(time after the edge starts in ps, fraction of the swing
/// completed)`, starting at `(0, 0)` and ending at fraction 1.
pub type Edge = Vec<(f64, f64)>;

fn header(tools: &Tools, dut: &Dut, c: &Conditions, title: &str) -> String {
    format!(
        "* {title}\n.include {}\n{}\n.temp {}\n.options gmin={GMIN}\nVdd vdd 0 {}\nX1 {} {}\n",
        tools.models.display(),
        dut.netlist,
        c.temp,
        c.vdd,
        dut.ports.join(" "),
        dut.name
    )
}

/// The times of a delay run, ps: the input rises at `t1` and falls at `t2`,
/// and the run ends at `t_end`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// Start of the input rise.
    pub t1: f64,
    /// Start of the input fall.
    pub t2: f64,
    /// End of the run.
    pub t_end: f64,
}

impl Window {
    /// A window that gives each edge `settle_ps` after the input finishes.
    pub fn new(rise: &Edge, fall: &Edge, settle_ps: f64) -> Window {
        let last = |e: &Edge| e.last().map_or(0.0, |p| p.0);
        let t1 = 100.0;
        let t2 = t1 + last(rise) + settle_ps;
        Window {
            t1,
            t2,
            t_end: t2 + last(fall) + settle_ps,
        }
    }
}

/// A transient deck: the input follows `rise` from `w.t1` and `fall` from
/// `w.t2`; the output drives `load_ff`. It measures `tphl` and `tplh` (delay
/// threshold to delay threshold) and `tf` and `tr` (output slew thresholds),
/// in seconds, and the output levels `vy_start`, `vy_mid` and `vy_end` just
/// before each input edge and at the end (volts).
pub fn delay(
    tools: &Tools,
    dut: &Dut,
    c: &Conditions,
    rise: &Edge,
    fall: &Edge,
    w: Window,
    load_ff: f64,
) -> String {
    let v = c.vdd;
    let mut pwl = vec![(0.0, 0.0)];
    pwl.extend(rise.iter().map(|&(t, f)| (w.t1 + t, f * v)));
    pwl.extend(fall.iter().map(|&(t, f)| (w.t2 + t, (1.0 - f) * v)));
    let pts: Vec<String> = pwl.iter().map(|(t, x)| format!("{t}p {x}")).collect();
    let (vd, lo, hi) = (c.delay * v, c.slew_lo * v, c.slew_hi * v);
    let step = (w.t_end / 20000.0).max(0.02);
    format!(
        "{}Vin a 0 pwl({})\nCl y 0 {load_ff}f\n.tran {step}p {t_end}p\n\
.meas tran tphl trig v(a) val={vd} rise=1 targ v(y) val={vd} fall=1\n\
.meas tran tf trig v(y) val={hi} fall=1 targ v(y) val={lo} fall=1\n\
.meas tran tplh trig v(a) val={vd} fall=1 targ v(y) val={vd} rise=1\n\
.meas tran tr trig v(y) val={lo} rise=1 targ v(y) val={hi} rise=1\n\
.meas tran vy_start find v(y) at={a}p\n.meas tran vy_mid find v(y) at={b}p\n.meas tran vy_end find v(y) at={c_}p\n\
.control\npre_osdi {}\nrun\n.endc\n.end\n",
        header(
            tools,
            dut,
            c,
            &format!("{} delay, load {load_ff} fF", dut.name)
        ),
        pts.join(" "),
        tools.osdi.display(),
        t_end = w.t_end,
        a = w.t1 - 1.0,
        b = w.t2 - 1.0,
        c_ = w.t_end - 1.0,
    )
}

/// A leakage deck for one input state: the supply power drawn from `vdd`
/// (`p_supply`, watts) and the output voltage (`v_out`, volts) at the DC
/// operating point. The output is given a `.nodeset` at its expected level,
/// because ngspice can return a failed operating point without an error when
/// the off-currents are tiny (RVT, FF, 0 °C).
pub fn leakage(tools: &Tools, dut: &Dut, c: &Conditions, input_high: bool) -> String {
    let (vin, vout) = if input_high {
        (c.vdd, 0.0)
    } else {
        (0.0, c.vdd)
    };
    format!(
        "{}Vin a 0 {vin}\n.nodeset v(y)={vout}\n.control\npre_osdi {}\nop\n\
let p_supply = -i(vdd)*{v}\nlet v_out = v(y)\nprint p_supply\nprint v_out\n.endc\n.end\n",
        header(
            tools,
            dut,
            c,
            &format!(
                "{} leakage, input {}",
                dut.name,
                if input_high { "high" } else { "low" }
            )
        ),
        tools.osdi.display(),
        v = c.vdd
    )
}

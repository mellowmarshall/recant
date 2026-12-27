use crate::lift_support::ir as lift_ir;
use recant_cli::args::{Engine, RunOpts};
use recant_emu::step::DEFAULT_STEPS;

/// The suite crate's root, compiled as the crate `suite`.
const SUITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);

/// The kernels crate's root, compiled as the crate `kernels`.
pub(crate) const KERNELS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

/// The iteration budget of a lifted run (stated once, in the library).
#[allow(unused_imports)]
pub(crate) use recant_cli::profile_trace::LIFT_BUDGET;

/// The suite's IR, compiled once per test binary.
pub(crate) fn suite_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| lift_ir::compile_crate_default(SUITE, "suite", 0))
}

/// The kernels' IR with debug info (`-C debuginfo=2`) and without,
/// compiled once per test binary each.
pub(crate) fn kernels_ir(debuginfo: u8) -> &'static str {
    static WITH: recant_meter::Once<String> = recant_meter::Once::new();
    static WITHOUT: recant_meter::Once<String> = recant_meter::Once::new();
    let once = if debuginfo == 0 { &WITHOUT } else { &WITH };
    once.get_or_init(|| lift_ir::compile_crate_default(KERNELS, "kernels", debuginfo))
}

/// The options of a forward profile from `store`.
pub(crate) fn opts(store: &[u32], fuel: u32, budget: u32) -> RunOpts {
    RunOpts {
        store: Some(store.to_vec()),
        backward: false,
        engine: Engine::Mir,
        fuel,
        budget,
        steps: DEFAULT_STEPS,
    }
}

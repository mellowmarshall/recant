//! CLI bindgen, C99 codegen, and native execution integration tests.

mod bindgen;
#[cfg(feature = "opt-in")]
mod bindgen_arm64_abi;
#[cfg(feature = "opt-in")]
mod bindgen_cpp;
mod bindgen_fixtures;
mod bindgen_go_reject;
mod bindgen_go_ts_tier2;
#[cfg(feature = "opt-in")]
mod bindgen_js;
#[allow(dead_code)]
#[path = "../common/bindgen_native.rs"]
mod bindgen_native;
#[cfg(feature = "opt-in")]
mod bindgen_python;
mod bindgen_v2;
mod bindgen_vectors;
mod cgen;
#[allow(dead_code)]
#[path = "../common/cgen_helpers.rs"]
mod cgen_helpers;
mod cgen_literal;
mod cgen_undo;
mod native_run;
#[allow(dead_code)]
#[path = "../common/prng_ref.rs"]
mod prng_ref;
#[allow(dead_code)]
#[path = "../common/support.rs"]
mod support;

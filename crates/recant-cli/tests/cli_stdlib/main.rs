//! CLI standard library, Edition 2027, and reference application integration tests.

mod app_authenticator;
mod app_auv_nav_tick;
mod app_beamformer;
mod app_grid_phasor;
mod app_leak_locator;
mod app_spike_sorter;
mod app_vibration_monitor;
mod apps_auv;
mod apps_battery;
#[allow(dead_code)]
#[path = "../common/bindgen_native.rs"]
mod bindgen_native;
mod burn_composite;
mod derived_ops;
mod ed2027;
mod engine_program;
#[allow(dead_code)]
#[path = "../common/prng_ref.rs"]
mod prng_ref;
mod secret;
mod signed;
mod stdlib;
mod stdlib_aes;
mod stdlib_beamform;
#[cfg(feature = "opt-in")]
mod stdlib_bend;
mod stdlib_bignum;
mod stdlib_checksum;
mod stdlib_cipher;
mod stdlib_codec;
#[cfg(feature = "opt-in")]
mod stdlib_codec_targets;
mod stdlib_cordic;
mod stdlib_ed2027;
mod stdlib_ed2027_artifacts;
mod stdlib_ekf;
mod stdlib_fft;
mod stdlib_filter;
mod stdlib_fips;
mod stdlib_fir_q15;
mod stdlib_galois;
mod stdlib_hmac;
mod stdlib_huffman;
mod stdlib_lz77;
mod stdlib_matrix;
mod stdlib_number;
mod stdlib_permute;
mod stdlib_pid_q15;
mod stdlib_poly1305;
mod stdlib_prng_ecc_transform;
mod stdlib_qconv;
mod stdlib_qgemm;
mod stdlib_qgemm_fixed;
mod stdlib_sha2;
mod stdlib_slice;
mod stdlib_sort;
mod stdlib_spike;
mod stdlib_sponge;
mod stdlib_v2;
mod stdlib_wavelet;
mod stdlib_x25519;
mod stdlib_xcorr;
mod stdlib_zlib;
#[allow(dead_code)]
#[path = "../common/support.rs"]
mod support;
mod with_uncompute;

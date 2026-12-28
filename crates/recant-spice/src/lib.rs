//! ASAP7 SPICE toolchain glue for the simulation gate (issue #14).
//!
//! The simulator is ngspice with BSIM-CMG compiled to OSDI by OpenVAF; the
//! device models are the ASAP7 PDK cards; the reference is the ASAP7
//! standard-cell Liberty characterization, and the cells are the official
//! extracted (PEX) netlists. `scripts/spice/setup.sh` fetches all of these
//! into a tools directory outside the repository.
//!
//! - [`asap7`]: the INVx1 check for one ASAP7 flavor and corner.
//! - [`card`]: convert ASAP7 HSPICE BSIM-CMG cards for ngspice OSDI, and set
//!   a parameter of one model (the leakage calibration uses `dvtshift`).
//! - [`pex`]: extract one cell from a PEX netlist and convert its devices.
//! - [`liberty`]: read a cell's NLDM tables and leakage from a Liberty file.
//! - [`deck`]: write delay and leakage decks for a single-input cell.
//! - [`ngspice`]: run a deck in batch mode and read its measurements.
//! - [`calibration`]: the fitted threshold shifts that align the cards with
//!   the Liberty leakage.
//! - [`compare`]: compare simulated delays and leakage with the Liberty data.
//! - [`devices`]: bare device instances with the cells' parameters, and the
//!   bare-device inverter that cross-checks them against the INVx1 leakage.
//! - [`tgate`]: transmission-gate on-resistance decks and their checks
//!   (issue #86); [`tgate_sweep`] runs them over supply, flavor and corner
//!   (binary `recant-tgate`), with each case's own fitted shifts and the
//!   cells' TGs of [`pex_tg`] (sizes and contact resistance from the PEX
//!   netlists); [`tgate_cap`] measures a TG's own output capacitance;
//!   [`tgate_tau`] writes the τ_stage summary that
//!   `recant-sim`'s preset is generated from; [`threshold`] measures the
//!   devices' |Vt|.
//! - [`clocks`]: ideal 8-phase S2LAL power clocks and adiabatic data
//!   drivers as PWL sources (issue #88).
//! - [`s2lal`]: the S2LAL quad-rail cells (design note from the paper),
//!   built from the dual-rail networks of [`s2lal_gates`]; [`s2lal_bench`]
//!   runs them through [`s2lal_tran`] and measures energy per operation
//!   with [`energy`], with the
//!   loads of [`s2lal_load`] and the waveform checks of [`s2lal_checks`];
//!   [`s2lal_static`] checks the fully static rules on the switch graph;
//!   [`s2lal_leakage`] measures leakage at DC; [`s2lal_reference`] holds
//!   the RC check and the conventional inverter; [`s2lal_sweep`] runs the
//!   energy-vs-ramp sweep (resumable through [`s2lal_cache`]; fits in
//!   [`s2lal_fit`]) and
//!   [`s2lal_report`] (with [`s2lal_report_clocks`]) writes it (binary `recant-s2lal`).
//! - [`clockgen`]: power-clock generators for one complementary clock pair
//!   (issue #105): the flying-inductor cell and the stepwise driver, with
//!   the gate-driver chain of [`clockgen_drive`]; [`clockgen_run`] runs them
//!   (measured by [`clockgen_measure`]) on linear loads or driving the S2LAL
//!   buffer; [`clockgen_wave`] shapes, perturbs and records clock waveforms;
//!   [`clockgen_sweep`] runs the experiments (results in
//!   [`clockgen_results`]) and [`clockgen_report`] writes them (binary
//!   `recant-clockgen`).
//!   The flying-inductor cell itself is [`clockgen_cell`].
//! - [`breakeven`]: the break-even map of S2LAL plus its power clock
//!   against CMOS over ramp time, supply, inductor Q and gate drive (issue
//!   #130), with the resonant gate drive of [`breakeven_gate`]; run by
//!   [`breakeven_sweep`] (follow-up runs in [`breakeven_followup`]),
//!   written by [`breakeven_report`] and
//!   [`breakeven_verdict`] (binary
//!   `recant-clockgen --breakeven`).
//! - [`presets`]: generate the ASAP7 node-preset values of `recant-sim`
//!   from the Liberty file (binary `recant-presets`); [`tgate_tau`] the
//!   τ_stage values from the T-gate sweep summary (binary `recant-tau`).
//! - Interconnect (issue #17): [`wire`] holds the ASAP7 layer and via RC
//!   of the platform's `setRC.tcl` and the π-model; [`wire_nets`] the
//!   routed-net statistics of Baseline A; [`lal2_wire`] maps them onto a
//!   2LAL stage, [`lal2_wire_deck`] wires the bench, [`lal2_wire_run`] and
//!   [`lal2_wire_report`] (with [`wire_tables`]) run and report it;
//!   [`cmos_cap`] measures the CMOS cells' capacitance and [`wire_preset`]
//!   generates the τ_stage wire term and the total k_C.

pub mod asap7;
pub mod audit;
mod audit_balance;
mod audit_checks;
pub mod audit_hier;
mod audit_hier_emit;
mod audit_hier_flatten;
mod audit_parse;
mod audit_parse_elem;
mod audit_pdk;
pub mod audit_report;
mod audit_report_md;
pub mod bank;
pub mod bank_anchor;
pub mod bank_ballast;
pub mod bank_ballast_cal;
pub mod bank_ballast_deck;
pub mod bank_block_cal;
pub mod bank_block_cal_run;
pub mod bank_block_control;
pub mod bank_burst;
pub mod bank_burst_summary;
pub mod bank_burst_trace;
pub mod bank_card_key;
pub mod bank_clampgen_bench;
pub mod bank_corner_antipodal;
pub mod bank_corner_antipodal_dc;
pub mod bank_corner_antipodal_pins;
pub mod bank_corner_beol_lut;
pub mod bank_corner_beol_lut_pins;
pub mod bank_corner_beol_lut_run;
pub mod bank_corner_block;
pub mod bank_corner_combined;
pub mod bank_corner_combined_pins;
pub mod bank_corner_combined_run;
pub mod bank_corner_derated_pins;
pub mod bank_corner_derated_tune;
pub mod bank_corner_direct_policy;
pub mod bank_corner_direct_policy_pins;
pub mod bank_corner_even_policy;
pub mod bank_corner_even_signoff;
pub mod bank_corner_even_signoff_pins;
pub mod bank_corner_even_slow_run;
pub mod bank_corner_evens;
pub mod bank_corner_evens_pins;
pub mod bank_corner_ff_ceiling;
pub mod bank_corner_ff_ceiling_pins;
pub mod bank_corner_g;
pub mod bank_corner_hot;
pub mod bank_corner_hot_pins;
pub mod bank_corner_hot_run;
pub mod bank_corner_hot_signoff;
pub mod bank_corner_hot_signoff_pins;
pub mod bank_corner_hot_signoff_run;
pub mod bank_corner_margins;
pub mod bank_corner_margins_pins;
pub mod bank_corner_parasitics;
pub mod bank_corner_real_trap;
pub mod bank_corner_real_trap_pins;
pub mod bank_corner_real_trap_run;
pub mod bank_corner_relock;
pub mod bank_corner_relock_pins;
pub mod bank_corner_relock_run;
pub mod bank_corner_signoff_model;
pub mod bank_corner_th;
pub mod bank_corner_th_pins;
pub mod bank_corner_th_run;
pub mod bank_corner_th_sweep;
pub mod bank_corner_trim;
pub mod bank_corner_trim_pins;
pub mod bank_corner_trim_run;
pub mod bank_cosim;
pub mod bank_cosim_coupled;
pub mod bank_cosim_deck;
pub mod bank_cosim_jobs;
pub mod bank_cosim_rot;
pub mod bank_cosim_run;
pub mod bank_cosim_sched;
pub mod bank_cosim_wire;
#[doc = "Energy and waveform summaries of the sustainer perturbation bench."]
pub mod bank_drift_summary;
#[doc = "Differential resonator detuning and reference jitter under real sustainers."]
pub mod bank_drift_trace;
pub mod bank_end_effect;
pub mod bank_eta_tsv;
pub mod bank_even;
pub mod bank_even_taps;
pub mod bank_g3_pass2b;
pub mod bank_g3_pass2b_run;
pub mod bank_g3_replay;
pub mod bank_g3_replay_mc;
pub mod bank_gate_drives;
#[doc = "Cycle-varying load capacitance on the harmonic reference bank."]
pub mod bank_load_trace;
pub mod bank_lock;
pub mod bank_lock_account;
pub mod bank_lock_ballast;
pub mod bank_loop;
pub mod bank_loop_run;
pub mod bank_margin;
pub mod bank_margins;
pub mod bank_one_mhz;
pub mod bank_phases;
pub mod bank_pkg;
pub mod bank_pkg_summary;
pub mod bank_pkg_trace;
pub mod bank_relock;
pub mod bank_relock_model;
pub mod bank_report;
pub mod bank_report_md;
pub mod bank_settle;
pub mod bank_sim;
pub mod bank_slow;
pub mod bank_slow_block;
pub mod bank_slow_block_logic;
pub mod bank_slow_block_seg;
pub mod bank_slow_block_uic;
pub mod bank_slow_cost;
pub mod bank_slow_gdc;
pub mod bank_slow_gdc_bench;
#[doc = "Coupled multi-rail DC controller (Fix C4)."]
pub mod bank_slow_gdc_c4;
#[doc = "Live multi-rail Fix C4 loop."]
pub mod bank_slow_gdc_c4_run;
pub mod bank_slow_gdc_deck;
#[doc = "Live closed-loop DC acquisition on the full 152-device SymTree plant."]
pub mod bank_slow_gdc_full;
#[doc = "Live 32-cycle and 64-cycle multi-rail step response."]
pub mod bank_slow_gdc_modes;
#[doc = "Four-rail live SymTree acquisition bench."]
pub mod bank_slow_gdc_multi;
mod bank_slow_gdc_multi_cal;
#[doc = "Four-phase SymTree deck and extraction."]
pub mod bank_slow_gdc_multi_deck;
pub mod bank_slow_parity;
pub mod bank_slow_parity_run;
pub mod bank_slow_run;
pub mod bank_slow_segment;
pub mod bank_spice;
pub mod bank_split;
pub mod bank_steady;
pub mod bank_step;
pub mod bank_sustainer;
pub mod bank_sustainer_summary;
pub mod bank_sustainer_trace;
pub mod bank_target;
pub mod bank_trace;
pub mod bank_traces;
pub mod bank_trap_cap;
pub mod bank_trap_cap_run;
pub mod bank_trap_corners;
pub mod bank_trap_feol;
pub mod bank_trap_g;
pub mod bank_trap_rails;
pub mod bank_trap_run;
pub mod bank_trap_trim;
pub mod breakeven;
pub mod breakeven_followup;
pub mod breakeven_gate;
pub mod breakeven_report;
pub mod breakeven_sweep;
pub mod breakeven_verdict;
pub mod calibration;
pub mod card;
pub mod cell_steady;
pub mod clockgen;
pub mod clockgen_cell;
pub mod clockgen_drive;
pub mod clockgen_measure;
pub mod clockgen_report;
pub mod clockgen_results;
pub mod clockgen_run;
pub mod clockgen_sweep;
pub mod clockgen_wave;
pub mod clocks;
pub mod cmos_cap;
pub mod compare;
pub mod coupled_steady;
pub mod deck;
pub mod devices;
pub mod energy;
pub mod gf180_r4lal;
pub mod harmonic;
pub mod harmonic_shape;
pub mod harness_env;
#[cfg(test)]
mod key_hygiene;
pub mod lal2;
pub mod lal2_balance;
pub mod lal2_chain;
pub mod lal2_chain_jobs;
pub mod lal2_chain_logic;
pub mod lal2_chain_rot;
pub mod lal2_chain_run;
pub mod lal2_chain_stage;
pub mod lal2_chain_text;
pub mod lal2_clampgen;
pub mod lal2_clampgen_report;
pub mod lal2_compare;
pub mod lal2_datapath_tsv;
pub mod lal2_deck_record;
pub mod lal2_decoder;
pub mod lal2_enable;
pub mod lal2_exch;
pub mod lal2_exch_10mhz;
pub mod lal2_exch_hier;
pub mod lal2_exch_hier_m;
pub mod lal2_exch_hier_report;
pub mod lal2_exch_hier_run;
pub mod lal2_exch_m;
pub mod lal2_exch_report;
pub mod lal2_exch_run;
pub mod lal2_front_jobs;
pub mod lal2_front_md;
pub mod lal2_front_report;
pub mod lal2_front_tsv;
pub mod lal2_logic;
pub mod lal2_prefix;
pub mod lal2_prefix_report;
pub mod lal2_report;
pub mod lal2_report_split;
pub mod lal2_restart;
pub mod lal2_restart_report;
pub mod lal2_restart_tsv;
pub mod lal2_rf;
pub mod lal2_rf_column;
pub mod lal2_rf_ports;
pub mod lal2_rf_report;
pub mod lal2_ring;
pub mod lal2_ring_report;
pub mod lal2_ring_run;
pub mod lal2_select;
pub mod lal2_split;
pub mod lal2_sweep;
pub mod lal2_symtree;
pub mod lal2_wire;
pub mod lal2_wire_deck;
pub mod lal2_wire_report;
pub mod lal2_wire_run;
pub mod liberty;
pub mod ngspice;
pub mod ngspice_budget;
pub mod ngspice_pool;
pub mod pex;
pub mod pex_tg;
pub mod presets;
pub mod r4lal_v2;
pub mod s2lal;
pub mod s2lal_bench;
pub mod s2lal_cache;
pub mod s2lal_checks;
pub mod s2lal_fit;
pub mod s2lal_gates;
pub mod s2lal_leakage;
pub mod s2lal_load;
pub mod s2lal_reference;
pub mod s2lal_report;
pub mod s2lal_report_clocks;
pub mod s2lal_static;
pub mod s2lal_sweep;
pub mod s2lal_tran;
mod s2lal_tran_retry;
pub mod schedule_signoff;
pub mod spatial_links;
pub mod steady_callers;
pub mod steady_key;
pub mod steady_lvt;
pub mod steady_margins;
pub mod steady_picks;
pub mod sweep_cache_key;
pub mod tank_schema;
pub mod tgate;
pub mod tgate_cap;
pub mod tgate_sweep;
pub mod tgate_tau;
pub mod threshold;
pub mod vdd_flavor;
pub mod vdd_flavor_candidates;
pub mod vdd_flavor_chain;
pub mod vdd_flavor_harmonic;
pub mod vdd_flavor_pick;
pub mod vdd_flavor_report;
pub mod vdd_flavor_report_devices;
pub mod vdd_flavor_results;
pub mod vdd_flavor_runs;
pub mod vdd_flavor_wire;
pub mod vdd_flavor_wire_probe;
pub mod vdd_flavor_wire_report;
pub mod wire;
pub mod wire_nets;
pub mod wire_preset;
pub mod wire_tables;

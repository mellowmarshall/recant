//! Consolidated integration tests for `recant-spice`.

mod asap7_extracts;
#[cfg(feature = "opt-in")]
mod asap7_invx1;
#[cfg(feature = "opt-in")]
mod bank;
#[cfg(feature = "opt-in")]
mod bank_anchor;
#[cfg(feature = "opt-in")]
mod bank_anchor_block;
mod bank_anchor_block_586;
mod bank_anchor_joint_586;
#[cfg(feature = "opt-in")]
mod bank_balance;
mod bank_ballast_cal_unit;
mod bank_ballast_unit;
#[cfg(feature = "opt-in")]
mod bank_block_control;
#[cfg(feature = "opt-in")]
mod bank_block_control_ten;
mod bank_block_step;
mod bank_block_step_586;
mod bank_burst;
mod bank_call_site_keys;
#[cfg(feature = "opt-in")]
mod bank_card_key;
mod bank_corner_closure_586;
mod bank_corner_frontend_586;
mod bank_corner_g_586;
mod bank_corner_real_trap_586;
mod bank_corner_relock_586;
mod bank_corner_residuals_586;
mod bank_corner_signoff_586;
#[cfg(feature = "opt-in")]
mod bank_cosim;
mod bank_drift;
#[cfg(feature = "opt-in")]
mod bank_drift_live;
#[cfg(feature = "opt-in")]
mod bank_end_effect;
#[cfg(feature = "opt-in")]
mod bank_even;
#[cfg(feature = "opt-in")]
mod bank_gate_drives;
#[cfg(feature = "opt-in")]
mod bank_gate_drives_block;
mod bank_key_hygiene_606;
#[cfg(feature = "opt-in")]
mod bank_loop;
#[cfg(feature = "opt-in")]
mod bank_margin;
#[cfg(feature = "opt-in")]
mod bank_margin_rails;
#[cfg(feature = "opt-in")]
mod bank_margin_sram;
mod bank_osdi_key;
#[cfg(feature = "opt-in")]
mod bank_phases;
mod bank_pkg;
#[cfg(feature = "opt-in")]
mod bank_pkg_live;
#[cfg(feature = "opt-in")]
mod bank_recentre;
#[cfg(feature = "opt-in")]
mod bank_recentre_block;
#[cfg(feature = "opt-in")]
mod bank_relock;
mod bank_relock_pick;
#[cfg(feature = "opt-in")]
mod bank_relock_sweep;
#[cfg(feature = "opt-in")]
mod bank_relock_turned;
#[cfg(feature = "opt-in")]
mod bank_slow;
#[cfg(feature = "opt-in")]
mod bank_slow_block;
#[cfg(feature = "opt-in")]
mod bank_slow_block_ballast;
#[cfg(feature = "opt-in")]
mod bank_slow_block_ballast_cal;
#[cfg(feature = "opt-in")]
mod bank_slow_block_symtree_g2;
mod bank_slow_block_symtree_g2_rule;
#[cfg(feature = "opt-in")]
mod bank_slow_block_symtree_g3;
mod bank_slow_block_symtree_g3_cached;
mod bank_slow_block_symtree_g3_go;
mod bank_slow_block_symtree_g3_loop;
#[cfg(feature = "opt-in")]
mod bank_slow_block_symtree_g3b;
#[cfg(feature = "opt-in")]
mod bank_slow_block_symtree_g3b_cached;
mod bank_slow_block_symtree_g3b_pins;
mod bank_slow_block_symtree_g3c_rules;
mod bank_slow_block_symtree_g3c_uic;
mod bank_slow_block_traps_unit;
#[cfg(feature = "opt-in")]
mod bank_slow_block_uic_parity;
mod bank_slow_block_uic_unit;
mod bank_slow_block_unit;
#[cfg(feature = "opt-in")]
mod bank_slow_gdc_c4_live;
#[cfg(feature = "opt-in")]
mod bank_slow_gdc_full_live;
#[cfg(feature = "opt-in")]
mod bank_slow_gdc_live;
#[cfg(feature = "opt-in")]
mod bank_slow_gdc_multi_live;
#[cfg(feature = "opt-in")]
mod bank_slow_parity_1536;
#[cfg(feature = "opt-in")]
mod bank_slow_parity_256;
mod bank_slow_parity_smoke;
#[cfg(feature = "opt-in")]
mod bank_slow_parity_smoke_live;
mod bank_slow_parity_unit;
#[cfg(feature = "opt-in")]
mod bank_steady;
#[cfg(feature = "opt-in")]
mod bank_step;
mod bank_sustainer;
#[cfg(feature = "opt-in")]
mod bank_sustainer_live;
#[cfg(feature = "opt-in")]
mod bank_trap_cap;
#[cfg(feature = "opt-in")]
mod bank_trap_cap_rails;
mod bank_trap_cap_unit;
#[cfg(feature = "opt-in")]
mod bank_trap_corners;
mod bank_trap_corners_unit;
#[cfg(feature = "opt-in")]
mod bank_trap_dir_g;
#[cfg(feature = "opt-in")]
mod bank_trap_evens;
#[cfg(feature = "opt-in")]
mod bank_trap_feol;
#[cfg(feature = "opt-in")]
mod bank_trap_one_mhz;
#[cfg(feature = "opt-in")]
mod bank_trap_one_mhz_rails;
#[cfg(feature = "opt-in")]
mod bank_trap_rails;
#[cfg(feature = "opt-in")]
mod bank_trap_run;
#[cfg(feature = "opt-in")]
mod bank_trap_trim;
#[cfg(feature = "opt-in")]
mod bank_traps;
#[cfg(feature = "opt-in")]
mod breakeven;
#[cfg(feature = "opt-in")]
mod clockgen;
mod cosim_step;
#[cfg(feature = "opt-in")]
mod coupled_steady;
mod deck_record;
#[cfg(feature = "opt-in")]
mod lal2;
mod lal2_chain;
#[cfg(feature = "opt-in")]
mod lal2_clampgen;
mod lal2_exch;
mod lal2_exch_hier;
#[cfg(feature = "opt-in")]
mod lal2_front;
mod lal2_front_md;
mod lal2_front_pins;
#[cfg(feature = "opt-in")]
mod lal2_prefix;
#[cfg(feature = "opt-in")]
mod lal2_restart;
#[cfg(feature = "opt-in")]
mod lal2_rf;
#[cfg(feature = "opt-in")]
mod lal2_ring;
mod lal2_symtree;
mod lal2_symtree_unit;
#[cfg(feature = "opt-in")]
mod lal2_wire;
mod ngspice_pool;
mod presets_gen;
#[cfg(feature = "opt-in")]
mod s2lal;
mod schedule_signoff;
mod schedule_signoff_bounds;
#[cfg(feature = "opt-in")]
mod schedule_signoff_live;
mod slow_block_fixtures;
mod steady_benches;
#[cfg(feature = "opt-in")]
mod steady_benches_sets;
#[cfg(feature = "opt-in")]
mod steady_callers;
mod steady_callers_rest;
#[cfg(feature = "opt-in")]
mod steady_callers_rest_relock;
#[cfg(feature = "opt-in")]
mod steady_loop_records;
#[cfg(feature = "opt-in")]
mod steady_lvt;
#[cfg(feature = "opt-in")]
mod steady_margins;
#[cfg(feature = "opt-in")]
mod steady_picks;
#[cfg(feature = "opt-in")]
mod steady_recentre;
mod sweep_cache_keys;
mod sweep_cache_replay;
#[cfg(feature = "opt-in")]
mod tgate;
#[cfg(feature = "opt-in")]
mod vdd_flavor;
#[cfg(feature = "opt-in")]
mod vdd_flavor_wire;
mod vf_cache_keys;

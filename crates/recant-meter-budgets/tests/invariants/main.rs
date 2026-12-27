//! Workspace-wide test tier, work budget, certificate-trust, fleet env-read,
//! and adaptive CI selector invariants. Lives in `recant-meter-budgets` so
//! scoped CI runs verify every invariant without compiling `recant-cli`.

mod budgets;
mod cert_trust;
mod fleet_reads;
mod ship_select;
mod tier_opt_in;
mod tier_targets;
mod tiers;

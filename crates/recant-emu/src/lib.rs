//! PISA-T functional emulator (issue #29): the golden reference for the
//! Recant-Core model and the compiler backend.
//!
//! The normative definition is `spec/isa/isa.bend`; this crate follows it
//! definition for definition: [`isa`] (instructions), [`encoding`]
//! (`encode`, canonical `decode`), [`machine`] (state and traps), [`step`]
//! (`fstep`, `bstep`, `run`), and [`code`] keeps a program's words
//! decoded for runs that fetch from a table. [`asm`] and [`disasm`] read and write the
//! README's assembly syntax, [`trace`] prints one line per step, and
//! [`check`] runs a program forward and back against its `.expect`
//! directives.

pub mod asm;
pub mod asm_operand;
pub mod check;
mod check_delta;
pub mod checkpoint;
mod checkpoint_index;
pub mod code;
#[doc = "Reversible debugging sessions for the PISA-T emulator."]
pub mod debug;
mod debug_cmd;
#[doc = "Machine-state conditions for conditional breakpoints, watchpoints and `until`."]
pub mod debug_cond;
mod debug_cond_lex;
mod debug_diff;
mod debug_display;
mod debug_fmt;
mod debug_help;
mod debug_inspect;
mod debug_marks;
pub mod disasm;
pub mod encoding;
pub mod family;
pub mod isa;
pub mod machine;
pub mod profile;
pub mod profile_arch;
mod profile_exec;
mod profile_flame;
mod profile_flame_svg;
mod profile_format;
pub mod profile_stack;
mod profile_symmetry;
pub mod spatial_cluster;
pub mod spatial_debug;
pub mod spatial_verify;
pub mod step;
mod step_fast;
mod step_slow;
pub mod trace;
pub mod trace_diff;
mod trace_diff_compare;
mod trace_diff_exec;
mod trace_diff_render;
mod vm_compile;
mod vm_compile_bwd;
mod vm_exec;
mod vm_ir;

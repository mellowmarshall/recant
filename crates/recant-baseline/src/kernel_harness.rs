//! The harness of the measured CMOS count ([`crate::kernel`] states the
//! method): a bare-metal RV32IM program, written at run time, that holds
//! the function's crate as a module, calls the function once through a
//! black-boxed function pointer on the inputs, stores each result word
//! to the testbench's result port and the number of words to its done
//! port; and its build with the toolchain's rustc.

use crate::memory_map::{DONE, RESULT};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The harness crate's name: the function `a::f` of crate `a` is
/// `harness::a::f` in it.
pub const CRATE: &str = "harness";

/// The parts every harness shares: the word conversions of the inputs
/// and results (the types the lifter reads: 1-, 8-, 16- and 32-bit
/// integers; a tuple is its fields in order), the port stores, the
/// reset entry, the panic handler and an allocator that is never used
/// (a crate may name `alloc`; a lifted function allocates nothing).
const COMMON: &str = r#"
trait W { fn w(x: u32) -> Self; }
macro_rules! word {
    ($($t:ty),*) => {$(
        impl W for $t { fn w(x: u32) -> Self { x as $t } }
        // zero-extended to the word, as the lifted program holds it
        impl Out for $t { fn out(self, put: &mut dyn FnMut(u32)) { put(self as u32 & (u32::MAX >> (32 - 8 * core::mem::size_of::<$t>()))) } }
    )*};
}
trait Out { fn out(self, put: &mut dyn FnMut(u32)); }
word!(u8, i8, u16, i16, u32, i32);
impl W for bool { fn w(x: u32) -> Self { x & 1 != 0 } }
impl Out for bool { fn out(self, put: &mut dyn FnMut(u32)) { put(self as u32) } }
macro_rules! tuple {
    ($($n:tt $t:ident),*) => {
        impl<$($t: Out),*> Out for ($($t,)*) {
            fn out(self, put: &mut dyn FnMut(u32)) { $(self.$n.out(put);)* }
        }
    };
}
tuple!(0 A, 1 B);
tuple!(0 A, 1 B, 2 C);
tuple!(0 A, 1 B, 2 C, 3 D);
tuple!(0 A, 1 B, 2 C, 3 D, 4 E);
tuple!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F);
tuple!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G);
tuple!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H);
fn store(at: usize, v: u32) { unsafe { core::ptr::write_volatile(at as *mut u32, v) } }
struct NoHeap;
unsafe impl core::alloc::GlobalAlloc for NoHeap {
    unsafe fn alloc(&self, _: core::alloc::Layout) -> *mut u8 { core::ptr::null_mut() }
    unsafe fn dealloc(&self, _: *mut u8, _: core::alloc::Layout) {}
}
#[global_allocator]
static HEAP: NoHeap = NoHeap;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { unsafe { core::arch::asm!("ebreak") }; loop {} }
core::arch::global_asm!(
    ".section .text.start, \"ax\"", ".globl _start", "_start:",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "li x\\r, 0", ".endr", "la sp, _stack_top", "call harness_main", "1: j 1b",
);
"#;

/// The harness source that calls the Rust function `path` (its first
/// segment the crate whose root is `root`) on `args`.
pub fn source(root: &Path, path: &str, args: &[u32]) -> String {
    let krate = path.split("::").next().unwrap_or(path);
    let holes = vec!["_"; args.len()].join(", ");
    let reads: Vec<String> = args
        .iter()
        .map(|a| format!("W::w(core::hint::black_box({a:#x}))"))
        .collect();
    format!(
        "#![no_std]\n#![no_main]\n#![allow(unused, unused_attributes, dead_code, unsafe_code, missing_docs)]\n\
         extern crate alloc;\n\
         #[path = {root:?}]\nmod {krate};\n{COMMON}\n\
         #[unsafe(no_mangle)]\nextern \"C\" fn harness_main() {{\n\
         \x20   let f: fn({holes}) -> _ = {path};\n\
         \x20   let f = core::hint::black_box(f);\n\
         \x20   let mut n = 0;\n\
         \x20   f({reads}).out(&mut |v| {{ store({RESULT:#x} + 4 * n, v); n += 1; }});\n\
         \x20   store({DONE:#x}, n as u32);\n}}\n",
        reads = reads.join(", "),
    )
}

/// The workspace root, whose `rust-toolchain.toml` picks the toolchain
/// that made the lifted IR.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build `src` (a harness) into the ELF `elf` with the toolchain's rustc
/// (`RUSTC`, else `rustc` in the workspace root) for RV32IM, with the
/// lifted IR's flags (`recant_lift::llvm::RUSTC_FLAGS`) and the
/// firmware's link script.
pub fn build(src: &Path, elf: &Path) -> Result<(), String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let link = crate::workload::firmware_dir().join("link.x");
    let out = Command::new(rustc)
        .args([
            "--edition",
            "2024",
            "--crate-type=bin",
            "--crate-name",
            CRATE,
        ])
        .args(["--target", crate::workload::TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", "debuginfo=0", "-C"])
        .arg(format!("link-arg=-T{}", link.display()))
        .arg("-o")
        .arg(elf)
        .arg(src)
        .current_dir(workspace())
        .output()
        .map_err(|e| format!("rustc: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().find(|l| l.starts_with("error")).unwrap_or("");
        return Err(format!("rustc failed for RV32IM: {first}"));
    }
    Ok(())
}

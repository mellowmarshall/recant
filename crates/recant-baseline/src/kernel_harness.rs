//! The harness of the measured CMOS count ([`crate::kernel`] states the
//! method): a bare-metal RV32IM program, written at run time, that links
//! or includes the function's crate, calls the function once through a
//! black-boxed function pointer on the inputs, stores each result word
//! to the testbench's result port and the number of words to its done
//! port; and its build with the toolchain's rustc.

use crate::memory_map::{DONE, RESULT};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The harness crate's name: the function `a::f` of crate `a` is
/// `harness::a::f` in it when included via `#[path]`.
pub const CRATE: &str = "harness";

/// Execution-ordered `(byte_offset, byte_width)` `!noundef` loads derived from
/// LLVM IR by [`crate::kernel::params_from_ir`]. Sealed so callers cannot pass
/// unverified offsets to `check_zero_fields` or reuse one function's field list
/// on another function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedFields {
    sym: String,
    fields: Vec<(usize, u8)>,
}

impl CheckedFields {
    pub(crate) fn new(sym: String, fields: Vec<(usize, u8)>) -> Self {
        Self { sym, fields }
    }

    /// The LLVM symbol whose body produced this checked field list.
    pub fn symbol(&self) -> &str {
        &self.sym
    }

    /// The verified `(byte_offset, byte_width)` fields, in execution order.
    pub fn fields(&self) -> &[(usize, u8)] {
        &self.fields
    }
}

/// How one Rust parameter is passed to the measured function in the harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param {
    /// A scalar integer (`bool`, `u8`..=`u64`, `i8`..=`i64`, `usize`, `isize`),
    /// read from one (or two little-endian, for 64-bit) `u32` input word(s).
    Scalar,
    /// A shared reference (`&T` where `T: ZeroInit`, i.e. scalars and
    /// fixed-size arrays `[T; N]`), safely zero-initialized with no `unsafe`
    /// and passed through `black_box`.
    Ref,
    /// A mutable reference (`&mut T` where `T: ZeroInit`, i.e. scalars and
    /// fixed-size arrays `[T; N]`), safely zero-initialized with no `unsafe`,
    /// passed through `black_box`, and black-boxed after the call so stores
    /// are not dropped.
    MutRef,
    /// A shared reference (`&T` where `T: Default`), initialized via
    /// `Default::default()` and verified zero in execution order strictly on
    /// the IR-proven initialized `!noundef` fields in [`CheckedFields`].
    RefChecked(CheckedFields),
    /// A mutable reference (`&mut T` where `T: Default`), initialized via
    /// `Default::default()`, verified zero in execution order strictly on the
    /// IR-proven initialized `!noundef` fields in [`CheckedFields`], passed
    /// through `black_box`, and black-boxed after the call.
    MutRefChecked(CheckedFields),
}

/// The parts every harness shares: the word conversions of the inputs
/// and results (1-, 8-, 16-, 32-, and 64-bit integers, `usize`/`isize`,
/// `()`, and tuples of them), the port stores, the reset entry, the panic
/// handler and an allocator that is never used (a crate may name `alloc`;
/// a lifted function allocates nothing).
const COMMON: &str = r#"
trait In { fn take(w: &[u32], at: &mut usize) -> Self; }
trait Out { fn out(self, put: &mut dyn FnMut(u32)); }
macro_rules! word {
    ($($t:ty),*) => {$(
        impl In for $t {
            fn take(w: &[u32], at: &mut usize) -> Self {
                let x = core::hint::black_box(w[*at]);
                *at += 1;
                x as $t
            }
        }
        // zero-extended to the word, as the lifted program holds it
        impl Out for $t {
            fn out(self, put: &mut dyn FnMut(u32)) {
                let mask = u32::MAX >> (32 - 8 * core::mem::size_of::<$t>());
                put((self as u32) & mask);
            }
        }
    )*};
}
word!(u8, i8, u16, i16, u32, i32, usize, isize);
impl In for bool {
    fn take(w: &[u32], at: &mut usize) -> Self {
        let x = core::hint::black_box(w[*at]);
        *at += 1;
        x & 1 != 0
    }
}
impl Out for bool { fn out(self, put: &mut dyn FnMut(u32)) { put(self as u32) } }
impl In for u64 {
    fn take(w: &[u32], at: &mut usize) -> Self {
        let lo = core::hint::black_box(w[*at]) as u64;
        let hi = core::hint::black_box(w[*at + 1]) as u64;
        *at += 2;
        lo | (hi << 32)
    }
}
impl In for i64 { fn take(w: &[u32], at: &mut usize) -> Self { u64::take(w, at) as i64 } }
impl Out for u64 {
    fn out(self, put: &mut dyn FnMut(u32)) {
        put(self as u32);
        put((self >> 32) as u32);
    }
}
impl Out for i64 { fn out(self, put: &mut dyn FnMut(u32)) { (self as u64).out(put) } }
impl Out for () { fn out(self, _put: &mut dyn FnMut(u32)) {} }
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
trait ZeroInit { fn zero_init() -> Self; }
macro_rules! zero_int {
    ($($t:ty),*) => {$(impl ZeroInit for $t { fn zero_init() -> Self { 0 } })*};
}
zero_int!(u8, i8, u16, i16, u32, i32, u64, i64, usize, isize);
impl ZeroInit for bool { fn zero_init() -> Self { false } }
impl<T: ZeroInit, const N: usize> ZeroInit for [T; N] {
    fn zero_init() -> Self { core::array::from_fn(|_| T::zero_init()) }
}
fn check_zero_fields<T: Default>(fields: &[(usize, u8)]) -> T {
    let val = T::default();
    if fields.is_empty() {
        panic!();
    }
    let base = (&val as *const T) as *const u8;
    let size = core::mem::size_of::<T>();
    let mut i = 0;
    while i < fields.len() {
        let (off, len) = fields[i];
        if off.checked_add(len as usize).is_none_or(|end| end > size) {
            panic!();
        }
        let nz = unsafe {
            match len {
                1 => core::ptr::read_unaligned(base.add(off)) != 0,
                2 => core::ptr::read_unaligned(base.add(off) as *const u16) != 0,
                4 => core::ptr::read_unaligned(base.add(off) as *const u32) != 0,
                8 => core::ptr::read_unaligned(base.add(off) as *const u64) != 0,
                _ => true,
            }
        };
        if nz {
            panic!();
        }
        i += 1;
    }
    val
}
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
/// segment the crate whose root is `root`) on scalar `args`.
pub fn source(root: &Path, path: &str, args: &[u32]) -> String {
    let params = vec![Param::Scalar; args.len()];
    source_for(Some(root), path, args, &params)
}

/// The harness source for `path` with explicit parameter passing shapes `params`.
///
/// When `root` is `Some(p)`, the crate is included via `#[path = p] mod {krate};`.
/// When `root` is `None`, the crate is linked as an external rlib (`extern crate {krate};`).
pub fn source_for(root: Option<&Path>, path: &str, args: &[u32], params: &[Param]) -> String {
    let krate = path.split("::").next().unwrap_or(path);
    let crate_decl = match root {
        Some(p) => format!("#[path = {p:?}]\nmod {krate};\n"),
        None => format!("extern crate {krate};\n"),
    };
    let holes: Vec<&str> = params
        .iter()
        .map(|p| match p {
            Param::Scalar => "_",
            Param::Ref | Param::RefChecked(_) => "&_",
            Param::MutRef | Param::MutRefChecked(_) => "&mut _",
        })
        .collect();
    let arg_lits: Vec<String> = args.iter().map(|a| format!("{a:#x}u32")).collect();
    let fmt_fields = |fields: &[(usize, u8)]| -> String {
        fields
            .iter()
            .map(|(off, len)| format!("({off}usize, {len}u8)"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut setup = String::new();
    let mut call_args = Vec::with_capacity(params.len());
    let mut after = String::new();
    for (idx, p) in params.iter().enumerate() {
        match p {
            Param::Scalar => {
                setup.push_str(&format!("    let a{idx} = In::take(&ARGS, &mut at);\n"));
                call_args.push(format!("a{idx}"));
            }
            Param::Ref => {
                setup.push_str(&format!("    let p{idx} = ZeroInit::zero_init();\n"));
                call_args.push(format!("core::hint::black_box(&p{idx})"));
            }
            Param::MutRef => {
                setup.push_str(&format!("    let mut p{idx} = ZeroInit::zero_init();\n"));
                call_args.push(format!("core::hint::black_box(&mut p{idx})"));
                after.push_str(&format!("    core::hint::black_box(&p{idx});\n"));
            }
            Param::RefChecked(cf) => {
                let fl = fmt_fields(cf.fields());
                setup.push_str(&format!("    let p{idx} = check_zero_fields(&[{fl}]);\n"));
                call_args.push(format!("core::hint::black_box(&p{idx})"));
            }
            Param::MutRefChecked(cf) => {
                let fl = fmt_fields(cf.fields());
                setup.push_str(&format!(
                    "    let mut p{idx} = check_zero_fields(&[{fl}]);\n"
                ));
                call_args.push(format!("core::hint::black_box(&mut p{idx})"));
                after.push_str(&format!("    core::hint::black_box(&p{idx});\n"));
            }
        }
    }
    format!(
        "#![no_std]\n#![no_main]\n#![allow(unused, unused_attributes, dead_code, unsafe_code, missing_docs)]\n\
         extern crate alloc;\n\
         {crate_decl}{COMMON}\n\
         #[unsafe(no_mangle)]\nextern \"C\" fn harness_main() {{\n\
         \x20   const ARGS: [u32; {nargs}] = [{arg_lits}];\n\
         \x20   let f: fn({holes}) -> _ = {path};\n\
         \x20   let f = core::hint::black_box(f);\n\
         \x20   let mut at = 0usize;\n\
         {setup}\
         \x20   if at != ARGS.len() {{ panic!(); }}\n\
         \x20   let mut n = 0;\n\
         \x20   f({call_args}).out(&mut |v| {{ store({RESULT:#x} + 4 * n, v); n += 1; }});\n\
         {after}\
         \x20   store({DONE:#x}, n as u32);\n}}\n",
        nargs = args.len(),
        arg_lits = arg_lits.join(", "),
        holes = holes.join(", "),
        call_args = call_args.join(", "),
    )
}

/// The workspace root, whose `rust-toolchain.toml` picks the toolchain
/// that made the lifted IR.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build `src` (a harness) into the ELF `elf` with the toolchain's rustc
/// (`rustc`, run in the workspace root) for RV32IM, the lifted IR's
/// target (`crate::workload::TARGET`, `recant_lift::llvm::RUSTC_TARGET`),
/// with its flags (`recant_lift::llvm::RUSTC_FLAGS`) and the firmware's
/// link script.
pub fn build(src: &Path, elf: &Path) -> Result<(), String> {
    build_with_extern(src, elf, None)
}

/// [`build`], optionally linking an external RV32IM crate `(name, rlib_path)`.
pub fn build_with_extern(
    src: &Path,
    elf: &Path,
    extern_rlib: Option<(&str, &Path)>,
) -> Result<(), String> {
    let link = crate::workload::firmware_dir().join("link.x");
    let mut cmd = Command::new("rustc");
    cmd.args(["--crate-type=bin", "--crate-name", CRATE])
        .args(["--target", crate::workload::TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", "debuginfo=0", "-C"])
        .arg(format!("link-arg=-T{}", link.display()));
    if let Some((name, rlib)) = extern_rlib {
        cmd.arg("--extern")
            .arg(format!("{name}={}", rlib.display()));
    }
    cmd.arg("-o").arg(elf).arg(src).current_dir(workspace());
    let out = cmd.output().map_err(|e| format!("rustc: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().find(|l| l.starts_with("error")).unwrap_or("");
        return Err(format!("rustc failed for RV32IM: {first}"));
    }
    Ok(())
}

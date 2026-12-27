use crate::cgen_helpers::width;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{file_diagnostic, file_refused_at, first_diagnostic, refused_at};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static DIR_ID: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct ModDir {
    path: PathBuf,
}

impl ModDir {
    pub(crate) fn new(tag: &str) -> Self {
        let id = DIR_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("recant-sh-w46-{}-{id}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp module dir");
        Self { path }
    }

    pub(crate) fn write(&self, rel: &str, body: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&full, body).expect("write module file");
        full
    }
}

impl Drop for ModDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn file_run_parity(path: &Path, src: &str, stores: &[Vec<u32>]) {
    let chk = recant(&["check".as_ref(), path.as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let part = emitted(path).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    let bin = native(&part);
    let w = width(&part);
    for ws in stores {
        let mut s = ws.clone();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run".as_ref(),
            path.as_os_str(),
            "--fuel".as_ref(),
            "4096".as_ref(),
            "--budget".as_ref(),
            "4096".as_ref(),
            "--store".as_ref(),
            c.as_ref(),
        ]);
        assert_eq!(r.code, Exit::Ok, "recant run failed:\n{src}\n{}", r.err);
        let want = r.out.trim_end().to_owned();
        let (code, got) = exec(bin.bin.path(), &["--store", &c]);
        assert_eq!(code, Some(0), "native fwd failed:\n{src}\ngot={got}");
        assert_eq!(got, want, "fwd mismatch:\n{src}");
        let end = want.replace("] m [", ",").replace(['[', ']', ' '], "");
        let (bcode, back) = exec(bin.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(bcode, Some(0), "native back failed:\n{src}\ngot={back}");
        let rb = recant(&[
            "run".as_ref(),
            path.as_os_str(),
            "--backward".as_ref(),
            "--fuel".as_ref(),
            "4096".as_ref(),
            "--budget".as_ref(),
            "4096".as_ref(),
            "--store".as_ref(),
            end.as_ref(),
        ]);
        assert_eq!(rb.code, Exit::Ok, "recant back failed:\n{src}\n{}", rb.err);
        assert_eq!(back, rb.out.trim_end(), "back mismatch:\n{src}");
    }
}

fn assert_both_refuse(cases: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (name, src) in cases {
        let c = first_diagnostic(src);
        let s = refused_at(src);
        if c.is_none() || s.is_none() {
            bad.push(format!("{name}: check={c:?} stage1={s:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_ed2026_generics_and_traits_and_invalid_impl_targets() {
    assert_both_refuse(&[
        (
            "ed2026_trait",
            "edition \"2026\"\ntrait Step {\n  fn step(&mut self);\n}\nprocedure main\n  skip\n",
        ),
        (
            "ed2026_pub_trait",
            "edition \"2026\"\npub trait Step {}\nprocedure main\n  skip\n",
        ),
        (
            "ed2026_gen_struct",
            "edition \"2026\"\nstruct Pair<T> { T a, T b }\nprocedure main\n  skip\n",
        ),
        (
            "ed2026_gen_enum",
            "edition \"2026\"\nenum Maybe<T> { None, Some(T) }\nprocedure main\n  skip\n",
        ),
        (
            "ed2026_gen_proc",
            "edition \"2026\"\nprocedure id<T>(x)\n  skip\nprocedure main\n  skip\n",
        ),
        (
            "ed2026_trait_impl",
            "edition \"2026\"\nimpl Step for Pair {}\nprocedure main\n  skip\n",
        ),
        (
            "non_named_impl_u32",
            "edition \"2027\"\nimpl u32 {}\nfn main() { skip }\n",
        ),
        (
            "non_named_impl_arr",
            "edition \"2027\"\nimpl [u32; 2] {}\nfn main() { skip }\n",
        ),
        (
            "non_named_impl_tup",
            "edition \"2027\"\nimpl (u32, u32) {}\nfn main() { skip }\n",
        ),
        (
            "secret_inherent_impl",
            "edition \"2027\"\nstruct S { v: u32 }\nimpl secret S {}\nfn main() { skip }\n",
        ),
        (
            "unconstrained_inherent",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\nimpl<T, U> Pair<T> { fn bump(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "unconstrained_trait",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Wrap<T> { v: T }\nimpl<T, U> Step for Wrap<T> { fn step(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        ("generic_main", "edition \"2027\"\nfn main<T>() { skip }\n"),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_trait_coherence_signature_bound_and_effect_errors() {
    assert_both_refuse(&[
        (
            "unknown_trait_impl",
            "edition \"2027\"\nstruct S { v: u32 }\nimpl Missing for S {}\nfn main() { skip }\n",
        ),
        (
            "unknown_trait_bound",
            "edition \"2027\"\nfn f<T: Missing>(x: &mut T) { skip }\nfn main() { skip }\n",
        ),
        (
            "missing_method",
            "edition \"2027\"\ntrait Step { const DELTA: u32; fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { const DELTA: u32 = 1 }\nfn main() { skip }\n",
        ),
        (
            "missing_const",
            "edition \"2027\"\ntrait Step { const DELTA: u32; fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&mut self) { self.v += 1 } }\nfn main() { skip }\n",
        ),
        (
            "extra_item",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&mut self) { self.v += 1 }\n fn bonus(&mut self) { self.v += 2 } }\nfn main() { skip }\n",
        ),
        (
            "borrow_mismatch",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "param_type_mismatch",
            "edition \"2027\"\ntrait Step { fn step(&mut self, n: &u32); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&mut self, n: &u64) { skip } }\nfn main() { skip }\n",
        ),
        (
            "const_type_mismatch",
            "edition \"2027\"\ntrait Step { const DELTA: u32; }\nstruct S { v: u32 }\nimpl Step for S { const DELTA: u64 = 1 }\nfn main() { skip }\n",
        ),
        (
            "const_fn_ret_mismatch",
            "edition \"2027\"\ntrait Tag { const fn id() -> u32; }\nstruct S { v: u32 }\nimpl Tag for S { const fn id() -> u64 { return 1 } }\nfn main() { skip }\n",
        ),
        (
            "duplicate_impl",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&mut self) { self.v += 1 } }\nimpl Step for S { fn step(&mut self) { self.v += 2 } }\nfn main() { skip }\n",
        ),
        (
            "overlapping_generic_impl",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Wrap<T> { v: T }\nimpl<T> Step for Wrap<T> { fn step(&mut self) { skip } }\nimpl Step for Wrap<u32> { fn step(&mut self) { self.v += 1 } }\nfn main() { skip }\n",
        ),
        (
            "unsatisfied_bound",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Plain { v: u32 }\np: Plain\nfn go<T: Step>(x: &mut T) { cant x.step() }\nfn main() { cant go(&mut p) }\n",
        ),
        (
            "ambiguous_const_fn",
            "edition \"2027\"\ntrait TagA { const fn id() -> u32; }\ntrait TagB { const fn id() -> u32; }\nstruct S { v: u32 }\nx: u32\nimpl TagA for S { const fn id() -> u32 { return 1 } }\nimpl TagB for S { const fn id() -> u32 { return 2 } }\nfn pick<T: TagA + TagB>(dst: &mut u32) { dst += T::id() }\nfn main() { cant pick::<S>(&mut x) }\n",
        ),
        (
            "dup_secret_recv",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct S { v: u32 }\nimpl Step for S { fn step(&mut secret secret self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "wider_effect_err",
            "edition \"2027\"\ntrait Pure { fn work(&mut self) needs [] fails []; }\nstruct S { v: u32 }\ns: S\nimpl Pure for S { fn work(&mut self) needs [Burn] fails [] { burn self.v } }\nfn main() { cant s.work() }\n",
        ),
        (
            "implicit_body_effect_err",
            "edition \"2027\"\ntrait Pure { fn work(&mut self) needs [] fails []; }\nstruct S { v: u32 }\ns: S\nimpl Pure for S { fn work(&mut self) { burn self.v } }\nfn main() { cant s.work() }\n",
        ),
        (
            "caller_effect_err",
            "edition \"2027\"\ntrait Burner { fn erase(&mut self) needs [Burn] fails []; }\nstruct S { v: u32 }\ns: S\nimpl Burner for S { fn erase(&mut self) needs [Burn] fails [] { burn self.v } }\nfn call_erase<T: Burner>(x: &mut T) needs [] fails [] { cant x.erase() }\nfn main() { cant call_erase(&mut s) }\n",
        ),
    ]);

    let dir = ModDir::new("priv-trait");
    dir.write(
        "lib.rc",
        "edition \"2027\"\ntrait Hidden { fn bump(&mut self); }\npub struct Counter { v: u32 }\nimpl Hidden for Counter { fn bump(&mut self) { self.v += 1 } }\n",
    );
    for (rel, src) in [
        (
            "call_priv.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nc: Counter\nfn main() { cant c.bump() }\n",
        ),
        (
            "bound_priv.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nc: Counter\nfn go<T: Hidden>(x: &mut T) { cant x.bump() }\nfn main() { cant go(&mut c) }\n",
        ),
    ] {
        let p = dir.write(rel, src);
        assert!(file_diagnostic(&p, src).is_some(), "check accepted {rel}");
        assert!(file_refused_at(&p).is_some(), "stage1 accepted {rel}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_law_l8_secret_leaks_and_generic_arity_and_depth_caps() {
    assert_both_refuse(&[
        (
            "leak_block_secret_arr",
            "edition \"2027\"\nstruct Block<T, const N: usize> { items: [T; N] }\nblk: Block<secret u32, 2>\nout: u32\nfn main() { out ^= blk.items[0] }\n",
        ),
        (
            "leak_slice_branch",
            "edition \"2027\"\narr: secret [u32; 2]\nout: u32\nfn check_slice<T>(s: &mut [T], dst: &mut u32) { if s[0] == 0 { dst += 1 } }\nfn main() { cant check_slice(&mut arr[0..2], &mut out) }\n",
        ),
        (
            "leak_local_scalar",
            "edition \"2027\"\nsec: secret u32\nout: u32\nfn copy_out<T>(src: &T, dst: &mut u32) { local tmp: T = 0 { tmp ^= src\n dst ^= tmp\n tmp ^= src } delocal tmp = 0 }\nfn main() { cant copy_out(&sec, &mut out) }\n",
        ),
        (
            "leak_local_array",
            "edition \"2027\"\nsec_arr: secret [u32; 2]\nout: u32\nfn copy_arr<T>(src: &T, dst: &mut u32) { local tmp: T { tmp ^= src\n dst ^= tmp[0]\n tmp ^= src } delocal tmp }\nfn main() { cant copy_arr(&sec_arr, &mut out) }\n",
        ),
        (
            "leak_struct_tuple_flow",
            "edition \"2027\"\nstruct Wrap<T> { pair: ([T; 2], u32) }\nw: Wrap<secret u32>\nout: u32\nfn main() { out ^= w.pair.0[0] }\n",
        ),
        (
            "leak_struct_tuple_branch",
            "edition \"2027\"\nstruct Wrap<T> { pair: ([T; 2], u32) }\nw: Wrap<secret u32>\nout: u32\nfn main() { if w.pair.0[0] == 0 { out += 1 } }\n",
        ),
        (
            "leak_local_tuple_flow",
            "edition \"2027\"\nsec: secret u32\nout: u32\nfn leak_tuple<T>(src: &T, dst: &mut u32) { local p: ([T; 2], u32) { p.0[0] ^= src\n dst ^= p.0[0]\n p.0[0] ^= src } delocal p }\nfn main() { cant leak_tuple(&sec, &mut out) }\n",
        ),
        (
            "leak_local_tuple_branch",
            "edition \"2027\"\nsec: secret u32\nout: u32\nfn branch_tuple<T>(src: &T, dst: &mut u32) { local p: ([T; 2], u32) { p.0[0] ^= src\n if p.0[0] == 0 { dst += 1 }\n p.0[0] ^= src } delocal p }\nfn main() { cant branch_tuple(&sec, &mut out) }\n",
        ),
        (
            "wrong_struct_arity",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\np: Pair<u32, u64>\nfn main() { skip }\n",
        ),
        (
            "missing_struct_args",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\np: Pair\nfn main() { skip }\n",
        ),
        (
            "const_in_type_slot",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\np: Pair<4>\nfn main() { skip }\n",
        ),
        (
            "type_in_const_slot",
            "edition \"2027\"\nstruct Block<T, const N: usize> { items: [T; N] }\nb: Block<u32, u32>\nfn main() { skip }\n",
        ),
        (
            "unresolved_type_param",
            "edition \"2027\"\nx: u32\nfn ghost<T>(v: &mut u32) { v += 1 }\nfn main() { cant ghost(&mut x) }\n",
        ),
        (
            "conflicting_inferred_type",
            "edition \"2027\"\na: u32\nb: u64\nfn same<T>(x: &mut T, y: &mut T) { skip }\nfn main() { cant same(&mut a, &mut b) }\n",
        ),
        (
            "lhs_const_param_write",
            "edition \"2027\"\nx: u32\nfn bad<T, const N: usize>(v: &mut T) { N += 1 }\nfn main() { cant bad::<u32, 4>(&mut x) }\n",
        ),
        (
            "shadow_const_param",
            "edition \"2027\"\nx: u32\nfn bad<T, const N: usize>(v: &mut T) { local N: u32 = 0 { skip } delocal N = 0 }\nfn main() { cant bad::<u32, 4>(&mut x) }\n",
        ),
        (
            "direct_cyclic_struct",
            "edition \"2027\"\nstruct Node<T> { next: Node<T> }\nn: Node<u32>\nfn main() { skip }\n",
        ),
        (
            "growing_cyclic_struct",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\nstruct Grow<T> { next: Grow<Pair<T>> }\ng: Grow<u32>\nfn main() { skip }\n",
        ),
        (
            "poly_rec_depth_cap",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\nx: u32\nfn boom<T>(v: &mut T) { local p: Pair<T> { cant boom(&mut p)\n recant boom(&mut p) } delocal p }\nfn main() { cant boom(&mut x) }\n",
        ),
        (
            "trait_cfn_param_ty_mismatch",
            "edition \"2027\"\ntrait Tag { const fn id(a: u32) -> u32; }\nstruct S { v: u32 }\nimpl Tag for S { const fn id(a: u64) -> u32 { return 1 } }\nfn main() { skip }\n",
        ),
        (
            "trait_cfn_param_arity_mismatch",
            "edition \"2027\"\ntrait Tag { const fn id(a: u32) -> u32; }\nstruct S { v: u32 }\nimpl Tag for S { const fn id() -> u32 { return 1 } }\nfn main() { skip }\n",
        ),
        (
            "bool_bits_scalar_lim",
            "edition \"2027\"\nconst fn lims<T>() -> u32 { return T::BITS }\nx: u32\nfn main() { x += lims::<bool>() }\n",
        ),
        (
            "bool_min_scalar_lim",
            "edition \"2027\"\nconst fn lims<T>() -> u32 { return T::MIN }\nx: u32\nfn main() { x += lims::<bool>() }\n",
        ),
        (
            "bool_max_scalar_lim",
            "edition \"2027\"\nconst fn lims<T>() -> u32 { return T::MAX }\nx: u32\nfn main() { x += lims::<bool>() }\n",
        ),
        (
            "u8_max_as_u32_lim",
            "edition \"2027\"\nconst fn lims<T>() -> u32 { return T::MAX }\nx: u32\nfn main() { x += lims::<u8>() }\n",
        ),
        (
            "u8_bits_plus_max_lim",
            "edition \"2027\"\nconst fn lims<T>() -> u32 { return T::BITS + T::MAX }\nx: u32\nfn main() { x += lims::<u8>() }\n",
        ),
        (
            "i8_min_as_i32_lim",
            "edition \"2027\"\nconst fn lims<T>() -> i32 { return T::MIN }\nx: i32\nfn main() { x += lims::<i8>() }\n",
        ),
        (
            "impl_trait_unknown_target",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nimpl Step for Ghost { fn step(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "impl_trait_wrong_target_arity",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Pair<T> { a: T, b: T }\nimpl Step for Pair<u32, u64> { fn step(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "impl_trait_missing_target_args",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Pair<T> { a: T, b: T }\nimpl Step for Pair { fn step(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "impl_trait_nested_unknown_target",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Wrap<T> { inner: T }\nimpl Step for Wrap<Ghost> { fn step(&mut self) { skip } }\nfn main() { skip }\n",
        ),
        (
            "impl_trait_arg_wrong_arity",
            "edition \"2027\"\ntrait Conv<T> { fn c(&mut self); }\nstruct Pair<T> { a: T, b: T }\nstruct S { v: u32 }\nimpl Conv<Pair<u32, u64>> for S { fn c(&mut self) { skip } }\nfn main() { skip }\n",
        ),
    ]);

    let items32: String = (0..32)
        .map(|i| format!("  fn f{i}(&mut self);\n"))
        .collect();
    let impl32: String = (0..32)
        .map(|i| format!("  fn f{i}(&mut self) {{ skip }}\n"))
        .collect();
    let ok32 = format!(
        "edition \"2027\"\ntrait T32 {{\n{items32}}}\nstruct S {{ v: u32 }}\nimpl T32 for S {{\n{impl32}}}\nfn main() {{ skip }}\n"
    );
    let f32 = Temp::with("trait_32_ok.rc", &ok32);
    assert!(emitted(f32.path()).is_some(), "32-item trait should pass");

    let items33: String = (0..33)
        .map(|i| format!("  fn f{i}(&mut self);\n"))
        .collect();
    let impl33: String = (0..33)
        .map(|i| format!("  fn f{i}(&mut self) {{ skip }}\n"))
        .collect();
    let bad_fn33 = format!(
        "edition \"2027\"\ntrait T33 {{\n{items33}}}\nstruct S {{ v: u32 }}\nimpl T33 for S {{\n{impl33}}}\nfn main() {{ skip }}\n"
    );
    assert!(
        refused_at(&bad_fn33).is_some(),
        "33-fn trait must cleanly refuse"
    );

    let consts33: String = (0..33).map(|i| format!("  const C{i}: u32;\n")).collect();
    let cimpl33: String = (0..33)
        .map(|i| format!("  const C{i}: u32 = {i}\n"))
        .collect();
    let bad_c33 = format!(
        "edition \"2027\"\ntrait C33 {{\n{consts33}}}\nstruct S {{ v: u32 }}\nimpl C33 for S {{\n{cimpl33}}}\nfn main() {{ skip }}\n"
    );
    assert!(
        refused_at(&bad_c33).is_some(),
        "33-const trait must cleanly refuse"
    );

    let cfns33: String = (0..33)
        .map(|i| format!("  const fn c{i}() -> u32;\n"))
        .collect();
    let cfimpl33: String = (0..33)
        .map(|i| format!("  const fn c{i}() -> u32 {{ return {i} }}\n"))
        .collect();
    let bad_cf33 = format!(
        "edition \"2027\"\ntrait F33 {{\n{cfns33}}}\nstruct S {{ v: u32 }}\nimpl F33 for S {{\n{cfimpl33}}}\nfn main() {{ skip }}\n"
    );
    assert!(
        refused_at(&bad_cf33).is_some(),
        "33-const-fn trait must cleanly refuse"
    );
}

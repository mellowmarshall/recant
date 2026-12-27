use crate::selfhost::root;
use crate::selfhost_cgen::refuse_all;
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const H: &str = "edition \"2027\"\nconst T = 2\nconst B: u8 = 3\nconst W: u64 = 3\nconst A: [u32; 2] = [1, 2]\nout: u32\nv: u32\n";
const ADD: &str = "fn add<const N: u32>(o: &mut u32) {\n  o += N\n}\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_const_generic_fn_instances_forward_and_backward() {
    let file = root().join("spec/lang/ed2027/const_generic_fns.rc");
    let part = emitted(&file).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    for seed in [0u32, 7, 4294967295] {
        let head = [seed, seed.wrapping_mul(2), seed & 255];
        let store = (0..width)
            .map(|i| head.get(i).copied().unwrap_or(0).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), rust_run(path, &store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_generic_errors_where_the_rust_compiler_does() {
    let m = |body: &str| format!("fn main() {{\n{body}\n}}\n");
    let cases = [
        format!(
            "{H}fn add<const N: u32,@>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!(
            "{H}fn add<@>(o: &mut u32) {{\n  o += 1\n}}\n{}",
            m("  cant add(&mut out)")
        ),
        format!(
            "{H}fn add<@N: u32>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!(
            "{H}fn add<const N@>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!(
            "{H}fn add<const N: @u8>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!("{H}{ADD}{}", m("  cant add::<@>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<3,@>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<A[1]@>(&mut out)")),
        format!(
            "{H}fn add<const N: u32, const @N: u32>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  cant add::<3, 4>(&mut out)")
        ),
        format!(
            "{H}fn add<const @v: u32>(o: &mut u32) {{\n  o += v\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!(
            "{H}fn add<const @T: u32>(o: &mut u32) {{\n  o += T\n}}\n{}",
            m("  cant add::<3>(&mut out)")
        ),
        format!("{H}fn @main<const N: u32>() {{\n  out += N\n}}\n"),
        format!(
            "{H}fn @T<const N: u32>(o: &mut u32) {{\n  o += N\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn g(o: &mut u32) {{\n  o += 1\n}}\n{}",
            m("  cant g@::<3>(&mut out)")
        ),
        format!("{H}{}", m("  cant @zz::<3>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<@v>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<@A>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<@W>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add::<@4294967296>(&mut out)")),
        format!("{H}{ADD}{}", m("  cant add@::<3, 4>(&mut out)")),
        format!("{H}{ADD}{}", m("  @cant add(&mut out)")),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  cant @add::<N>(o)\n}}\n{}",
            m("  cant add::<1>(&mut out)")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  for @N in 0..2 {{\n    o += 1\n  }}\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  local @N: u32 = 0 {{\n    o += 1\n  }} delocal N = 0\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(@N: &mut u32) {{\n  N += 1\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  o += @N.x\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  @N += 1\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  @N <=> o\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  o <=> @N\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}fn g(o: &u32) {{\n  out += o\n}}\nfn add<const N: u32>(o: &mut u32) {{\n  cant g(&@N)\n}}\n{}",
            m("  out += 1")
        ),
        format!(
            "{H}small: u8\nfn add<const N: u32>(o: &mut u8) {{\n  @o += N\n}}\n{}",
            m("  cant add::<300>(&mut small)")
        ),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  o += @q\n}}\n{}",
            m("  cant add::<1>(&mut out)")
        ),
        format!("{H}{ADD}{}", m("  cant add::<3>(&mut out)\n  out += @x")),
        format!(
            "{H}{ADD}fn sum<const N: u32>(o: &mut u32) {{\n  for i in @0..N {{\n    o += 1\n  }}\n}}\n{}",
            m("  cant sum::<3>(&mut out)\n  cant sum::<0>(&mut out)")
        ),
        format!("{H}{ADD}{}", m("  @cant add::<3>(&mut out, &v)")),
    ];
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_valid_const_generic_forms_it_cannot_specialize_yet() {
    let m = |body: &str| format!("fn main() {{\n{body}\n}}\n");
    for src in [
        format!("{H}{ADD}{}", m("  out += 1")),
        format!(
            "{H}fn add<const N: u32>(o: &mut u32) {{\n  o += N + q\n}}\n{}",
            m("  out += 1")
        ),
    ] {
        let f = Temp::with("limit.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_none(), "{src}");
    }
}

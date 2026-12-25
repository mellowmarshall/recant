use crate::analyze_lifted::{ARRAYS, KERNELS, arrays_ir, kernels_ir};
use crate::support::{Temp, recant, recant_in};
use recant_cli::exit::Exit;

#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn whole_quarter_round_uses_the_measured_count() {
    let f = Temp::with("qr-measured.ll", kernels_ir(0));
    let p = f.path().to_str().expect("UTF-8 path");
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = std::path::Path::new(KERNELS)
        .strip_prefix(here)
        .expect("under the crate");
    let root = root.to_str().expect("UTF-8 path");
    assert!(root.starts_with(".."), "{root}");
    let store = "0x11111111,0x1020304,0x9b8d6f43,0x1234567";
    let common = [
        "--lift",
        "kernels::qr",
        "--store",
        store,
        "--cmos-rv32",
        root,
    ];
    let run = |head: &[&str]| recant_in(here, &[head, &common[..]].concat());
    let measured = "\"n_cmos\":25,\"n_cmos_from\":\"measured\"";
    let a = run(&["analyze", p, "--json"]);
    assert_eq!(a.code, Exit::Ok, "{a:?}");
    assert!(a.out.contains("\"cmos\":\"measured\""), "{}", a.out);
    assert_eq!(a.out.matches(measured).count(), 2, "{}", a.out);
    let j = run(&["profile", p, "--energy", "--json"]);
    assert_eq!(j.code, Exit::Ok, "{j:?}");
    assert_eq!(j.out.matches(measured).count(), 2, "{}", j.out);
    let e = run(&["profile", p, "--energy"]);
    assert_eq!(e.code, Exit::Ok, "{e:?}");
    assert_eq!(
        e.out.matches("N_CMOS = 25 (measured").count(),
        2,
        "{}",
        e.out
    );
}

#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn cmos_rv32_measures_memory_backed_kernel_with_integer_only_store() {
    let ir = Temp::with("arrays-cmos-measured.ll", arrays_ir());
    let f = ir.path().to_str().expect("UTF-8 path");
    let int_only = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "0x12345678",
        "--cmos-rv32",
        ARRAYS,
        "--json",
    ]);
    assert_eq!(int_only.code, Exit::Ok, "{int_only:?}");
    assert!(
        int_only.out.contains("\"n_cmos_from\":\"measured\""),
        "{}",
        int_only.out
    );
    let with_zeros = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "0x12345678,0,0,0,0,0,0,0,0",
        "--cmos-rv32",
        ARRAYS,
        "--json",
    ]);
    assert_eq!(with_zeros.code, Exit::Ok, "{with_zeros:?}");
    assert_eq!(int_only.out, with_zeros.out);
}

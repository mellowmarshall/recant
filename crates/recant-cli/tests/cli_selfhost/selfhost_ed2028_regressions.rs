use crate::selfhost_ed2028_neg::SIMPLE;
#[cfg(feature = "opt-in")]
use crate::selfhost_impl::run_parity;
use crate::selfhost_params::refused_at;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
#[cfg(feature = "opt-in")]
use std::fmt::Write;

fn check_limit(src: &str, at: usize) {
    let f = Temp::with("ed2028_limit.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{}", chk.err);
    assert_eq!(refused_at(src), Some(at));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn spatial_scratch_compiles_four_thousand_updates_and_refuses_exhaustion() {
    let updates = |n| SIMPLE.replace("send q, x", &("x += 1; ".repeat(n) + "send q, x"));
    run_parity(&updates(4000), 1, &[(&[7], &[])]);
    check_limit(&updates(16000), 0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn spatial_module_tables_refuse_the_first_unrecorded_name() {
    for (prefix, suffix) in [
        ("", ": u32"),
        ("fn ", "() { skip }"),
        ("const fn ", "() -> u32 { 1 }"),
    ] {
        let mut decls = String::new();
        for i in 0..1025 {
            writeln!(decls, "{prefix}g{i}{suffix}").unwrap();
        }
        let src = SIMPLE.replace("region A", &(decls + "region A"));
        check_limit(&src, src.find("g1023").unwrap());
    }
    let mut secrets = String::new();
    for i in 0..1023 {
        writeln!(secrets, "secret g{i}: u32").unwrap();
    }
    let src = SIMPLE.replace("region A {", &(secrets + "region A { secret extra: u32;"));
    check_limit(&src, src.find("extra").unwrap());
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn spatial_parameters_and_secret_locals_refuse_overflow() {
    let params = (0..129)
        .map(|i| format!("p{i}: u32"))
        .collect::<Vec<_>>()
        .join(", ");
    let src = SIMPLE.replace(
        "fn put()",
        &format!("fn test({params}) {{ skip }} fn put()"),
    );
    check_limit(&src, src.find("p127:").unwrap());

    let local = "local secret h: u32 = 0 { skip } delocal h = 0; ";
    let src = SIMPLE.replace("send q, x", &(local.repeat(513) + "send q, x"));
    check_limit(&src, src.find("h: u32").unwrap() + 511 * local.len());
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn const_argument_storage_is_bounded_across_endpoints() {
    let params = (0..410)
        .map(|i| format!("const N{i}: u32"))
        .collect::<Vec<_>>()
        .join(", ");
    let args = (0..410)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mut source = String::from("edition \"2028\"\nregion A {\n");
    for i in 0..10 {
        writeln!(source, "x{i}: u32").unwrap();
    }
    for i in 0..10 {
        writeln!(source, "fn put{i}<{params}>(v: u32) {{ send q{i}, v }}").unwrap();
    }
    source.push_str("fn start() {\n");
    for i in 0..10 {
        writeln!(source, "cant put{i}::<{args}>(x{i})").unwrap();
    }
    source.push_str("}\n}\nregion B {\n");
    for i in 0..10 {
        writeln!(source, "y{i}: u32").unwrap();
    }
    source.push_str("fn take() {\n");
    for i in 0..10 {
        writeln!(source, "recv q{i}, y{i}").unwrap();
    }
    source.push_str("}\n}\n");
    for i in 0..10 {
        writeln!(source, "channel q{i}: Stream<u32, 1> from A to B").unwrap();
    }
    source.push_str("fn main() { cant A::start(); cant B::take() }\n");
    check_limit(&source, source.rfind("406, 407").unwrap());
}

#[test]
fn unsupported_spatial_const_function_calls_refuse_at_the_capacity() {
    let src = SIMPLE
        .replace(
            "region A",
            "const fn cap(n: u32) -> u32 { n + 1 }\nconst C = cap(1)\nregion A",
        )
        .replace("u32, 1>", "u32, C>");
    check_limit(&src, src.find("C>").unwrap());
}

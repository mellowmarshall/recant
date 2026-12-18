#![allow(dead_code)]

use std::path::Path;

pub fn whole() -> &'static str {
    crate::key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

pub fn whole_dbg2() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let full =
            crate::key_gen_ir::ir_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
        let sym = symbol(full);
        crate::key_gen_ir::slice(full, &[sym.as_str()])
    })
}

pub fn standalone() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::pid_fft_ir::compile_modules(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            0,
            &["fft", "xcorr"],
        )
    })
}

pub fn standalone_dbg2() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::pid_fft_ir::compile_modules(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            2,
            &["fft", "xcorr"],
        )
    })
}

pub fn host_wide_slice() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("xcorr-host-wide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        std::fs::write(
            &lib,
            "#![no_std]\n#[unsafe(no_mangle)]\npub fn write_wide(out: &mut [i64]) {\n    let mut i = 0;\n    while i < out.len() {\n        out[i] = i as i64;\n        i += 1;\n    }\n}\n",
        )
        .expect("write host fixture");
        let text = crate::ir::compile_crate_for(
            lib.to_str().expect("utf8"),
            "wide_host",
            0,
            recant_lift::llvm::HOST_TARGET,
        );
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

pub fn symbol(ir: &str) -> String {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with("5xcorr11direct_into"))
        .expect("the symbol of `xcorr::direct_into`")
        .to_string()
}

pub fn edit(ir: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    crate::key_gen_ir::edit(ir, &symbol(ir), needle, f)
}

pub fn outer_counter(ir: &str) -> (String, String) {
    let body = crate::key_gen_ir::body(ir, &symbol(ir));
    let gep = body
        .lines()
        .find(|l| l.contains("getelementptr inbounds nuw [8 x i8], ptr %out.0, i32 "))
        .expect("outer store GEP");
    let (_, tail) = gep.split_once("ptr %out.0, i32 ").expect("GEP index");
    let counter = tail
        .split([',', ' ', '\t'])
        .next()
        .expect("counter SSA")
        .to_string();
    let phi_needle = format!("{counter} = phi i32 ");
    let phi = body
        .lines()
        .find(|l| l.contains(&phi_needle))
        .expect("outer counter phi");
    let next = phi
        .split('[')
        .skip(1)
        .filter_map(|arm| arm.split(',').next().map(str::trim))
        .find(|val| val.starts_with('%'))
        .expect("outer counter next SSA")
        .to_string();
    (counter, next)
}

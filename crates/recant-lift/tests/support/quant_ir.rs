use std::process::Command;

pub const PATH: &str = "workloads::quant::multiply_by_quantized_multiplier";

fn compile_quant(manifest: &str, tmp: &str, debuginfo: u8) -> String {
    let dir = std::path::Path::new(tmp).join(format!(
        "workloads-quant-{}-{debuginfo}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temporary directory");
    let quant = std::path::Path::new(manifest)
        .join("../recant-workloads/src/quant.rs")
        .canonicalize()
        .expect("production quant.rs");
    let root = dir.join("lib.rs");
    std::fs::write(
        &root,
        format!("#![no_std]\nextern crate alloc;\n#[path = {quant:?}]\npub mod quant;\n"),
    )
    .expect("write crate root");
    let ir = dir.join("quant.ll");
    let status = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
        .args([
            "--crate-type=lib",
            "--crate-name",
            "workloads",
            "--emit=llvm-ir",
        ])
        .args(["--target", recant_lift::llvm::RUSTC_TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
        .arg(&ir)
        .arg(&root)
        .status()
        .expect("rustc runs");
    assert!(
        status.success(),
        "compile quant.rs with debuginfo={debuginfo}"
    );
    let text = std::fs::read_to_string(ir).expect("read LLVM IR");
    std::fs::remove_dir_all(dir).expect("remove scratch IR");
    text
}

pub fn ir(debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        2 => &IR2,
        _ => panic!("unsupported debuginfo={debuginfo}"),
    };
    slot.get_or_init(|| {
        compile_quant(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

pub fn near_misses() -> [(String, &'static str, &'static str); 2] {
    let ir = ir(0);
    let replace = |from: &str, to: &str| {
        assert_eq!(ir.matches(from).count(), 1, "one occurrence of {from}");
        ir.replacen(from, to, 1)
    };
    [
        (
            replace("shl nsw i64 %_0.i, %0", "lshr i64 %_0.i, %0"),
            "64-bit `zext` `%0` outside the two-word form",
            "64-bit instruction `%0` outside the two-word form",
        ),
        (
            replace("@vtable.0 = private", "@vtable.9000 = private"),
            "the panic argument `@vtable.0` has no definition in the module",
            "the panic argument `@vtable.0` has no definition in the module",
        ),
    ]
}

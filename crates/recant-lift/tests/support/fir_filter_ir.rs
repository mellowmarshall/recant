use std::path::Path;

pub const UMIN_ARGS: &str = "@llvm.umin.i32(i32 range(i32 0, 1073741824) %x.1";

pub fn whole() -> &'static str {
    crate::key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

pub fn standalone() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("fir-filter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../recant-workloads/src/fir.rs")
            .canonicalize()
            .expect("the workloads' fir source");
        let lib = dir.join("lib.rs");
        let root = format!("#![no_std]\nextern crate alloc;\n#[path = {src:?}]\npub mod fir;\n");
        std::fs::write(&lib, root).expect("the crate root");
        let text = crate::ir::compile_crate_for(
            lib.to_str().expect("utf8"),
            "workloads",
            0,
            recant_lift::llvm::RUSTC_TARGET,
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
        .find(|s| s.ends_with("3fir11filter_into"))
        .expect("the symbol of `fir::filter_into`")
        .to_string()
}

pub fn edit(ir: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    crate::key_gen_ir::edit(ir, &symbol(ir), needle, f)
}

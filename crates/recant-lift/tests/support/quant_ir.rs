use std::process::Command;

pub const REQUANTIZE: &str = "workloads::quant::requantize";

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

pub fn requantize_edit(dbg: u8, from: &str, to: &str) -> String {
    let ir = ir(dbg);
    let start = ir
        .match_indices("define ")
        .map(|(i, _)| i)
        .find(|&i| {
            ir[i..]
                .lines()
                .next()
                .unwrap()
                .contains("5quant10requantize(")
        })
        .expect("requantize definition");
    let end = start + ir[start..].find("\n}").expect("end of requantize");
    let body = &ir[start..end];
    assert_eq!(body.matches(from).count(), 1, "one occurrence of {from}");
    format!(
        "{}{}{}",
        &ir[..start],
        body.replacen(from, to, 1),
        &ir[end..]
    )
}

pub fn requantize_near_misses(dbg: u8) -> Vec<(&'static str, String)> {
    let original = ir(dbg);
    let formatter = original
        .lines()
        .find(|l| l.starts_with("define internal noundef zeroext i1 @_RNvXsR_"))
        .expect("i64 Debug::fmt definition");
    let header = formatter.split_once('(').unwrap().0;
    let symbol = header.rsplit_once(' ').unwrap().1;
    let edit = |a, b| requantize_edit(dbg, a, b);
    vec![
        (
            "wide signext",
            edit(
                "10requantize(i32 noundef %acc",
                "10requantize(i32 noundef signext %acc",
            ),
        ),
        (
            "conflicting ABI attributes",
            edit(
                "noundef signext %output_zero_point",
                "noundef signext zeroext %output_zero_point",
            ),
        ),
        (
            "wrong cast source width",
            edit("sext i8 %output_zero_point", "sext i16 %output_zero_point"),
        ),
        (
            "wrong intrinsic range width",
            edit("i64 range(i64 -128, 128)", "i64 range(i32 -128, 128)"),
        ),
        (
            "equal range endpoints",
            edit("range(i64 -128, 128)", "range(i64 -128, -128)"),
        ),
        (
            "invalid truncation flag",
            edit("trunc i64 %max.self.i", "trunc exact i64 %max.self.i"),
        ),
        (
            "missing formatter",
            original.replacen(header, &format!("{header}.missing"), 1),
        ),
        (
            "wrong formatter type",
            original.replacen(header, &header.replace("i1 ", "i32 "), 1),
        ),
        (
            "nonlocal formatter",
            original.replacen(header, &header.replace("internal", "dso_local"), 1),
        ),
        (
            "wrong formatter symbol",
            edit(
                &format!("store ptr {symbol}, ptr %_14"),
                "store ptr @vtable.0, ptr %_14",
            ),
        ),
        (
            "wide store of a narrow value",
            edit("store i64 %_0.i.i, ptr", "store i64 %act.0, ptr"),
        ),
        (
            "alloca use outside the panic block",
            edit(
                "  ret i8 %_0",
                "  store i8 0, ptr %min1.i, align 1\n  ret i8 %_0",
            ),
        ),
        (
            "panic pointer escaping to a global",
            edit(
                "store ptr %min1.i, ptr %args.i",
                "store ptr %min1.i, ptr @alloc_escape",
            ),
        ),
    ]
}

pub fn panic_store_constants(dbg: u8) -> [String; 2] {
    let body = requantize_edit(
        dbg,
        "store ptr %min1.i, ptr %args.i",
        "store i32 ptrtoint (ptr @panic_data to i32), ptr %args.i",
    );
    [
        format!(
            "{body}\n@panic_data = private unnamed_addr constant [8 x i8] c\"12345678\", align 8\n"
        ),
        format!(
            "{body}\n@panic_data = private unnamed_addr global [8 x i8] c\"12345678\", align 8\n"
        ),
    ]
}

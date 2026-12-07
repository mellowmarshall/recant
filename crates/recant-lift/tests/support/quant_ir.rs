use std::process::Command;

pub const REQUANTIZE: &str = "workloads::quant::requantize";

pub const PATH: &str = "workloads::quant::multiply_by_quantized_multiplier";

fn compile_quant(manifest: &str, tmp: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-quant-standalone-d{debuginfo}");
    crate::ir::cached_build(
        &tag,
        &[recant_lift::llvm::RUSTC_TARGET.as_bytes(), &[debuginfo]],
        || {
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
        },
    )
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
            "64-bit `lshr` `%_12` outside the two-word form",
            "64-bit instruction `%_12` outside the two-word form",
        ),
        (
            replace("@vtable.0 = private", "@vtable.9000 = private"),
            "the panic argument `@vtable.0` has no definition in the module",
            "the panic argument `@vtable.0` has no definition in the module",
        ),
    ]
}

pub fn requantize_edit(dbg: u8, from: &str, to: &str) -> String {
    body_edit(ir(dbg), REQUANTIZE_AT, from, to)
}

pub const REQUANTIZE_AT: &str = "5quant10requantize(";

pub const MULTIPLIER_AT: &str = "5quant32multiply_by_quantized_multiplier(";

pub const WHOLE_MULTIPLIER: &str = "recant_workloads::quant::multiply_by_quantized_multiplier";

pub const WHOLE_REQUANTIZE: &str = "recant_workloads::quant::requantize";

fn body_span(ir: &str, at: &str) -> (usize, usize) {
    let start = ir
        .match_indices("define ")
        .map(|(i, _)| i)
        .find(|&i| ir[i..].lines().next().unwrap().contains(at))
        .unwrap_or_else(|| panic!("definition of {at}"));
    (
        start,
        start + ir[start..].find("\n}").expect("end of definition"),
    )
}

pub fn body_edit(ir: &str, at: &str, from: &str, to: &str) -> String {
    let (start, end) = body_span(ir, at);
    let body = &ir[start..end];
    assert_eq!(body.matches(from).count(), 1, "one occurrence of {from}");
    format!(
        "{}{}{}",
        &ir[..start],
        body.replacen(from, to, 1),
        &ir[end..]
    )
}

fn first_token<'a>(ir: &'a str, at: &str, after: &str) -> &'a str {
    let (start, end) = body_span(ir, at);
    let body = &ir[start..end];
    let from = body
        .find(after)
        .unwrap_or_else(|| panic!("{after} in {at}"))
        + after.len();
    let len = body[from..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
        .expect("end of token");
    &body[from..from + len]
}

pub struct Edit {
    pub what: &'static str,
    pub path: &'static str,
    pub ir: String,
    pub want: String,
}

fn whole_sliced(ir: &str) -> (String, String) {
    let mul = crate::key_gen_ir::symbol(
        ir,
        "recant_workloads",
        "quant",
        "multiply_by_quantized_multiplier",
    );
    let req = crate::key_gen_ir::symbol(ir, "recant_workloads", "quant", "requantize");
    (
        crate::key_gen_ir::slice(ir, &[&mul]),
        crate::key_gen_ir::slice(ir, &[&req, &mul]),
    )
}

pub fn whole_near_misses(ir: &str) -> [Edit; 5] {
    let (mul_ir, req_ir) = whole_sliced(ir);
    let req = |from: &str, to: &str| body_edit(&req_ir, REQUANTIZE_AT, from, to);
    let scope = first_token(&req_ir, REQUANTIZE_AT, "!noalias !");
    let scoped = format!("store i64 %_0.i.i, ptr %min1.i, align 8, !noalias !{scope}");
    let vtable = first_token(&mul_ir, MULTIPLIER_AT, "dereferenceable(16) @vtable.");
    let vtable_def = format!("@vtable.{vtable} = ");
    assert_eq!(mul_ir.matches(&vtable_def).count(), 1, "one {vtable_def}");
    let edit = |what, path, ir, want: &str| Edit {
        what,
        path,
        ir,
        want: want.to_string(),
    };
    [
        edit(
            "empty wrapping argument range",
            WHOLE_REQUANTIZE,
            req("range(i64 -32768, -65535)", "range(i64 -32768, -32768)"),
            "range(i64 -32768, -32768) %_0.i.i3)`",
        ),
        edit(
            "wrapping argument range of another width",
            WHOLE_REQUANTIZE,
            req("range(i64 -32768, -65535)", "range(i32 -32768, -65535)"),
            "range(i32 -32768, -65535) %_0.i.i3)`",
        ),
        edit(
            "panic-path store scope with no definition",
            WHOLE_REQUANTIZE,
            req(
                &scoped,
                "store i64 %_0.i.i, ptr %min1.i, align 8, !noalias !999999",
            ),
            "the metadata `!999999` has no definition in the module",
        ),
        edit(
            "logical shift of the scaled input",
            WHOLE_MULTIPLIER,
            body_edit(
                &mul_ir,
                MULTIPLIER_AT,
                "shl nsw i64 %_0.i, %0",
                "lshr i64 %_0.i, %0",
            ),
            "`%_12` outside the two-word form",
        ),
        edit(
            "TryFromIntError vtable with no definition",
            WHOLE_MULTIPLIER,
            mul_ir.replacen(&vtable_def, &format!("@vtable.{vtable}9000 = "), 1),
            &format!("the panic argument `@vtable.{vtable}` has no definition in the module"),
        ),
    ]
}

pub fn whole_mutants(ir: &str) -> [(&'static str, &'static str, String); 4] {
    let (mul_ir, req_ir) = whole_sliced(ir);
    let mul = |from: &str, to: &str| body_edit(&mul_ir, MULTIPLIER_AT, from, to);
    let req = |from: &str, to: &str| body_edit(&req_ir, REQUANTIZE_AT, from, to);
    [
        (
            "saturation to i32::MAX - 1",
            WHOLE_MULTIPLIER,
            mul("[ 2147483647, ", "[ 2147483646, "),
        ),
        (
            "remainder at the threshold rounded away",
            WHOLE_MULTIPLIER,
            mul(
                "icmp sgt i32 %remainder.i, %threshold.i",
                "icmp sge i32 %remainder.i, %threshold.i",
            ),
        ),
        (
            "zero point subtracted",
            WHOLE_REQUANTIZE,
            req("add nsw i64 %_0.i2, %_0.i", "sub nsw i64 %_0.i2, %_0.i"),
        ),
        (
            "lower clamp to the upper bound",
            WHOLE_REQUANTIZE,
            req(
                "select i1 %_7.i, i8 %act.0, i8 %1",
                "select i1 %_7.i, i8 %act.1, i8 %1",
            ),
        ),
    ]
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

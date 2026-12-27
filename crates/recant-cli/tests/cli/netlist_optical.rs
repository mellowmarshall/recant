#![doc = "End-to-end CLI and cross-engine (R-MIR + recant-emu) parity tests for `recant netlist --target optical`."]

use std::path::Path;

use crate::cli_json::parse;
use crate::support::{Temp, no_tools, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_netlist::emit_rc::load_module;
use recant_netlist::optical_sim::{simulate_forward, simulate_reverse};
use recant_netlist::optical_synth::synthesize_mesh;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

#[test]
fn netlist_optical_emits_json_summary_and_mesh_file_for_real_kernels() {
    let root = repo_root();
    let tools = no_tools();
    let dir = Temp::new("netlist-optical-out");
    std::fs::create_dir_all(dir.path()).unwrap();

    let adder4 = root.join("crates/recant-netlist/kernels/adder4.rc");
    let r = recant_tools(
        &[
            "netlist",
            adder4.to_str().unwrap(),
            "--target",
            "optical",
            "--width",
            "4",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    assert_eq!(r.out.lines().count(), 1);
    let d = parse(&r.out);
    assert_eq!(d.field("schema").as_str(), "recant.netlist.optical.v1");
    assert_eq!(d.field("target").as_str(), "optical");
    assert_eq!(d.field("top").as_str(), "adder4");
    assert_eq!(d.field("width").as_i64(), 4);
    let m = d.field("metrics");
    assert_eq!(m.field("waveguide_count").as_i64(), 16);
    assert_eq!(m.field("data_waveguides").as_i64(), 16);
    assert_eq!(m.field("ancilla_waveguides").as_i64(), 0);
    let mzi = m.field("mzi_count").as_i64();
    assert!(mzi > 0 && m.field("phase_shifter_count").as_i64() == 2 * mzi);
    assert!(m.field("optical_depth").as_i64() > 0);
    assert!(m.field("insertion_loss_db").as_f64() > 0.0);
    assert_eq!(m.field("garbage_bits").as_i64(), 0);
    assert_eq!(m.field("oeo_absorptions").as_i64(), 0);
    assert!(d.field("zero_garbage").as_bool());
    assert_eq!(d.field("verified_vectors").as_i64(), 2);
    assert!(d.field("reverse_verified").as_bool());
    assert!(d.field("out").is_null());
    assert!(d.field("mesh").as_str().contains("clements_mesh adder4"));

    let r_sum = recant_tools(
        &[
            "netlist",
            adder4.to_str().unwrap(),
            "--target",
            "optical",
            "--width",
            "4",
            "--verify",
        ],
        &tools,
    );
    assert_eq!(r_sum.code, Exit::Ok, "stderr: {}", r_sum.err);
    assert!(
        r_sum.out.contains("module adder4 [optical]:"),
        "{}",
        r_sum.out
    );
    assert!(
        r_sum.out.contains("verified=2 reverse_verified=true"),
        "{}",
        r_sum.out
    );

    let mux4 = root.join("crates/recant-netlist/kernels/mux4.rc");
    let mux_out = dir.path().join("mux4.mzi");
    let r_mux = recant_tools(
        &[
            "netlist",
            mux4.to_str().unwrap(),
            "--target",
            "optical",
            "--width",
            "4",
            "--zero",
            "d",
            "--verify",
            "--json",
            "-o",
            mux_out.to_str().unwrap(),
        ],
        &tools,
    );
    assert_eq!(r_mux.code, Exit::Ok, "stderr: {}", r_mux.err);
    let d = parse(&r_mux.out);
    assert_eq!(d.field("schema").as_str(), "recant.netlist.optical.v1");
    assert_eq!(d.field("gates").field("fredkin").as_i64(), 16);
    assert!(d.field("metrics").field("crossing_count").as_i64() > 0);
    assert_eq!(d.field("metrics").field("ancilla_waveguides").as_i64(), 16);
    assert!(d.field("zero_garbage").as_bool());
    assert_eq!(d.field("verified_vectors").as_i64(), 2);
    assert!(d.field("reverse_verified").as_bool());
    assert!(!d.field("out").is_null() && d.field("mesh").is_null());
    let mesh_txt = std::fs::read_to_string(&mux_out).unwrap();
    assert!(mesh_txt.starts_with("clements_mesh mux4\n"));
    assert!(mesh_txt.contains("mzi fredkin "));

    let bitonic = root.join("spec/lang/examples/scoped/bitonic8.rc");
    let r_bit = recant_tools(
        &[
            "netlist",
            bitonic.to_str().unwrap(),
            "--target",
            "optical",
            "--zero",
            "hist",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r_bit.code, Exit::Ok, "stderr: {}", r_bit.err);
    let d = parse(&r_bit.out);
    assert_eq!(d.field("schema").as_str(), "recant.netlist.optical.v1");
    assert_eq!(d.field("top").as_str(), "bitonic8");
    assert_eq!(d.field("width").as_i64(), 32);
    assert!(d.field("gates").field("fredkin").as_i64() >= 768);
    assert!(d.field("metrics").field("optical_depth").as_i64() > 0);
    assert!(d.field("metrics").field("insertion_loss_db").as_f64() > 0.0);
    assert!(d.field("zero_garbage").as_bool());
    assert_eq!(d.field("verified_vectors").as_i64(), 5);
    assert!(d.field("reverse_verified").as_bool());

    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let r_cmos_default = recant_tools(
        &["netlist", qr.to_str().unwrap(), "--verify", "--json"],
        &tools,
    );
    let r_cmos_explicit = recant_tools(
        &[
            "netlist",
            qr.to_str().unwrap(),
            "--target",
            "cmos",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r_cmos_default.code, Exit::Ok);
    assert_eq!(r_cmos_explicit.code, Exit::Ok);
    assert_eq!(r_cmos_default.out, r_cmos_explicit.out);
}

#[test]
fn netlist_optical_matches_recant_emu_and_stdlib_kernels_forward_and_backward() {
    let root = repo_root();
    let tools = no_tools();

    let stdlib_src = concat!(
        "edition \"2027\"\n",
        "import \"std/bits.rc\" as bits\n",
        "import \"std/crypto.rc\" as crypto\n",
        "x: u32\n",
        "y: u32\n",
        "q: crypto::ChaChaQuad\n",
        "#[budget(erased_bits <= 0)]\n",
        "fn main() {\n",
        "  cant bits::rot_mix(&mut x, &mut y)\n",
        "  cant q.quarter_round()\n",
        "}\n",
        "// run: [0x12345678, 0x9abcdef0, 0x11111111, 0x01020304, 0x9b8d6f43, 0x01234567] -> [0x789ab456, 0xe2266aa6, 0xea2a92f4, 0xcb1cf8ce, 0x4581472e, 0x5881c4bb]\n",
    );
    let stdlib_file = Temp::with("stdlib_optical_mix.rc", stdlib_src);
    let stdlib_path = stdlib_file.path().to_str().unwrap();

    let r_opt = recant_tools(
        &[
            "netlist",
            stdlib_path,
            "--target",
            "optical",
            "--top",
            "stdlib_optical_mix",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r_opt.code, Exit::Ok, "stderr: {}", r_opt.err);
    let d = parse(&r_opt.out);
    assert_eq!(d.field("schema").as_str(), "recant.netlist.optical.v1");
    assert_eq!(d.field("width").as_i64(), 32);
    assert!(d.field("zero_garbage").as_bool());
    assert_eq!(d.field("verified_vectors").as_i64(), 1);
    assert!(d.field("reverse_verified").as_bool());
    assert!(d.field("metrics").field("mzi_count").as_i64() > 0);
    assert!(d.field("metrics").field("insertion_loss_db").as_f64() > 0.0);

    let r_emu_both = recant(&[
        "run",
        stdlib_path,
        "--store",
        "0x12345678,0x9abcdef0,0x11111111,0x01020304,0x9b8d6f43,0x01234567",
        "--engine",
        "both",
        "--round-trip",
    ]);
    assert_eq!(r_emu_both.code, Exit::Ok, "stderr: {}", r_emu_both.err);
    assert!(
        r_emu_both.out.contains("engines: match"),
        "{}",
        r_emu_both.out
    );
    assert!(
        r_emu_both.out.contains("roundtrip: ok"),
        "{}",
        r_emu_both.out
    );

    let (_, m) = load_module(stdlib_file.path()).unwrap();
    let mesh = synthesize_mesh(&m, 32, &[]).unwrap();
    let start = vec![
        0x1234_5678,
        0x9abc_def0,
        0x1111_1111,
        0x0102_0304,
        0x9b8d_6f43,
        0x0123_4567,
    ];
    let opt_mid = simulate_forward(&mesh, &start).unwrap();
    let opt_back = simulate_reverse(&mesh, &opt_mid).unwrap();
    assert_eq!(opt_back, start);

    let emu_fwd = recant(&[
        "run",
        stdlib_path,
        "--store",
        "0x12345678,0x9abcdef0,0x11111111,0x01020304,0x9b8d6f43,0x01234567",
        "--engine",
        "emu",
    ]);
    assert_eq!(emu_fwd.code, Exit::Ok, "stderr: {}", emu_fwd.err);
    let want_line = format!("{opt_mid:?}");
    assert!(
        emu_fwd.out.contains(&want_line),
        "emu={:?} optical={want_line}",
        emu_fwd.out
    );

    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let qr_emu = recant(&[
        "run",
        qr.to_str().unwrap(),
        "--store",
        "0x11111111,0x01020304,0x9b8d6f43,0x01234567",
        "--engine",
        "emu",
    ]);
    assert_eq!(qr_emu.code, Exit::Ok, "stderr: {}", qr_emu.err);
    let (_, m_qr) = load_module(&qr).unwrap();
    let mesh_qr = synthesize_mesh(&m_qr, 32, &[]).unwrap();
    let qr_mid = simulate_forward(
        &mesh_qr,
        &[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567],
    )
    .unwrap();
    assert!(qr_emu.out.contains(&format!("{qr_mid:?}")));
    assert_eq!(
        simulate_reverse(&mesh_qr, &qr_mid).unwrap(),
        vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567]
    );
}

#[test]
fn netlist_optical_handles_burn_oeo_and_usage_errors() {
    let root = repo_root();
    let tools = no_tools();
    let qr = root.join("spec/lang/examples/chacha_quarter_round.rc");
    let qr_s = qr.to_str().unwrap();

    let bad = recant_tools(&["netlist", qr_s, "--target", "photonic"], &tools);
    assert_eq!(bad.code, Exit::Usage, "stderr: {}", bad.err);
    assert!(bad.err.contains("unknown target"), "stderr: {}", bad.err);

    let dup = recant_tools(
        &["netlist", qr_s, "--target", "cmos", "--target", "optical"],
        &tools,
    );
    assert_eq!(dup.code, Exit::Usage, "stderr: {}", dup.err);
    assert!(dup.err.contains("twice"), "stderr: {}", dup.err);

    let burn_src = "// run: [3, 5] -> [0, 8]\na b\n\nprocedure main\n  b += a;\n  burn a\n";
    let burn_file = Temp::with("optical_burn_oeo.rc", burn_src);
    let r = recant_tools(
        &[
            "netlist",
            burn_file.path().to_str().unwrap(),
            "--target",
            "optical",
            "--top",
            "optical_burn_oeo",
            "--verify",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "stderr: {}", r.err);
    let d = parse(&r.out);
    assert_eq!(d.field("schema").as_str(), "recant.netlist.optical.v1");
    assert_eq!(d.field("metrics").field("oeo_absorptions").as_i64(), 32);
    assert_eq!(d.field("metrics").field("garbage_bits").as_i64(), 32);
    assert!(!d.field("zero_garbage").as_bool());
    assert_eq!(d.field("verified_vectors").as_i64(), 1);
    assert!(!d.field("reverse_verified").as_bool());
}

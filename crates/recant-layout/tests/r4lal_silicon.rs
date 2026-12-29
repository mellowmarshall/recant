//! `.rc` programs compiled to checked GF180MCU macros, and external cell libraries.

use std::collections::BTreeMap;
use std::path::PathBuf;

use recant_layout::gds::{GdsCell, HierarchicalGds, write_hierarchical};
use recant_layout::r4lal::compile::{SiliconBuild, Source, compile_netlist, compile_rc};
use recant_layout::r4lal::gds_in::read_gds;
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use recant_layout::rules::{Dbu, Layer};
use recant_layout::shapes::{Layout, Rect};
use recant_netlist::asta_char::TechNode;
use recant_netlist::asta_types::AstaConfig;
use recant_netlist::emit_rc::parse_module;
use recant_netlist::optical_synth::synthesize_module;
use recant_netlist::r4lal::R4lalCellKind;
use recant_netlist::r4lal_lower::lower_rev_circuit_r4lal;

const DBU: Dbu = Dbu { num: 5, den: 1 };
const MAJ: Source<'_> = Source {
    name: "cuccaro_maj",
    text: include_str!("../../recant-netlist/kernels/cuccaro_maj.rc"),
    width: 1,
    zero: &[],
};
const ACCUM: Source<'_> = Source {
    name: "rev_accum2",
    text: include_str!("../../recant-netlist/kernels/rev_accum2.rc"),
    width: 2,
    zero: &[],
};
const ADDER: Source<'_> = Source {
    name: "adder4",
    text: include_str!("../../recant-netlist/kernels/adder4.rc"),
    width: 4,
    zero: &[],
};
const ROTARY: Source<'_> = Source {
    name: "lifting_rotary_mixer",
    text: include_str!("../../recant-netlist/kernels/transformer/lifting_rotary_mixer.rc"),
    width: 4,
    zero: &[],
};
const BITLINEAR: Source<'_> = Source {
    name: "bitlinear_ternary_schoolbook",
    text: include_str!("../../recant-netlist/kernels/transformer/bitlinear_ternary_schoolbook.rc"),
    width: 4,
    zero: &[],
};
const RELU_CLAMP: Source<'_> = Source {
    name: "branchless_relu_clamp4",
    text: include_str!("../../recant-netlist/kernels/transformer/branchless_relu_clamp4.rc"),
    width: 4,
    zero: &[],
};

fn build(source: &Source<'_>, lib: &CellLibrary) -> SiliconBuild {
    compile_rc(source, lib, &SignoffSetup::analytical()).expect(source.name)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rc_kernels_compile_to_clean_macros_with_matched_spice_and_asta() {
    let lib = CellLibrary::builtin().unwrap();
    for source in [MAJ, ACCUM, ADDER] {
        let b = build(&source, lib);
        b.verdict().unwrap();
        assert!(b.check.is_clean(), "{}", b.check.summary());
        assert_eq!(b.check.transistors as u64, b.net.metrics.transistor_count);
        assert_eq!(b.check.nets, 2 * b.net.wires.len() + 6);
        for c in &b.clock {
            assert!(c.r_tree_ohm > 0.1 && c.c_tree_f > 1e-14 && c.elmore_s > 0.0);
        }
        let file = read_gds(&b.gds, DBU).unwrap();
        assert_eq!(file.cells[source.name].refs.len(), b.placed_cells);
        assert!(b.spice.contains("\nRtp0_") && b.spice.contains("\nRs"));
        assert_eq!(
            b.gds,
            build(&source, lib).gds,
            "output is not deterministic"
        );
    }
    let maj = build(&MAJ, lib).net.metrics.kind_counts;
    for kind in [
        R4lalCellKind::CuccaroMaj,
        R4lalCellKind::CuccaroUma,
        R4lalCellKind::Cnot,
        R4lalCellKind::Buf,
    ] {
        assert!(maj[&kind] > 0);
    }
}

#[test]
fn transformer_kernels_pass_signoff_on_measured_cells_at_unchanged_limits() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let limits = AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k);
    for source in [ROTARY, BITLINEAR, RELU_CLAMP] {
        let b = compile_rc(&source, lib, &setup).unwrap();
        b.verdict().unwrap();
        assert!(b.check.is_clean() && b.asta.passed, "{}", b.summary());
        assert_eq!(b.check.transistors as u64, b.net.metrics.transistor_count);
        assert_eq!(b.check.mim_caps, 8);
        assert!(b.asta.provenance.starts_with("[S] ENGINE1_JSON"));
        let (balance, q) = (&b.asta.balance, &b.asta.resonant_q);
        assert!(balance.raw_delta_c_over_c < 2.0 / limits.tank_q);
        assert!(q.q_breakeven * (1.0 + limits.min_q_breakeven_margin) < limits.tank_q);
        assert!(b.sim_spice.len() < b.spice.len());
    }
}

#[test]
fn every_logic_cell_kind_places_and_routes_in_one_macro() {
    let text = "s a b c\n\nprocedure main\n  b ^= a;\n  a ^= s & b;\n  c ^= 1;\n  b ^= c;\n  \
                a ^= b;\n  a ^= c;\n  c ^= a & b;\n  s <=> b";
    let source = Source {
        name: "mixed",
        text,
        width: 1,
        zero: &[],
    };
    let b = build(&source, CellLibrary::builtin().unwrap());
    b.verdict().unwrap();
    assert!(b.net.metrics.kind_counts.contains_key(&R4lalCellKind::Mux));
    for v in 0..16u32 {
        let input: Vec<u32> = (0..4).map(|k| (v >> k) & 1).collect();
        let out = b.net.simulate(&input).unwrap();
        assert_eq!(b.net.simulate_reverse(&out).unwrap(), input);
    }
}

fn renamed_library(dir: &std::path::Path) -> PathBuf {
    let lib = CellLibrary::builtin().unwrap();
    lib.export(dir).unwrap();
    let file = read_gds(&std::fs::read(dir.join("library.gds")).unwrap(), DBU).unwrap();
    let cells: Vec<GdsCell> = file
        .cells
        .iter()
        .map(|(name, c)| {
            let mut labels = c.labels.clone();
            let mut rects = c.rects.clone();
            let (comp, pplus) = (Layer(22, 0), Layer(31, 0));
            let bands: Vec<Rect> = rects.iter().filter(|r| r.0 == pplus).map(|r| r.1).collect();
            for (l, r) in &mut rects {
                let pmos = bands.iter().any(|b| b.y0 < r.y0 && r.y1 < b.y1);
                if *l == comp && pmos && r.h() == 200 {
                    r.y1 -= 20;
                }
            }
            if name == "r4lal2w_buf" {
                for l in labels.iter_mut().filter(|l| l.text == "a_h") {
                    l.text = "IN_P".into();
                }
            }
            GdsCell {
                layout: Layout {
                    name: name.replace("r4lal2w", "ext"),
                    rects,
                    labels,
                    ..Layout::default()
                },
                refs: Vec::new(),
            }
        })
        .collect();
    let hier = HierarchicalGds {
        top: "ext_buf".into(),
        cells,
    };
    std::fs::write(
        dir.join("library.gds"),
        write_hierarchical(&hier, DBU).unwrap(),
    )
    .unwrap();
    let spice = std::fs::read_to_string(dir.join("library.spice")).unwrap();
    let core = spice.find(".ends r4lal2w_core").unwrap();
    let (core, rest) = spice.split_at(core);
    let spice = format!("{}{rest}", core.replace("w=1.000u", "w=0.900u"));
    let spice = spice.replace("r4lal2w", "ext").replace(
        ".subckt ext_buf a_h a_l q_h q_l phi_prev phi_cur vdd vss\n",
        ".subckt ext_buf q_h q_l a_l in_p vss vdd phi_cur phi_prev\nVin in_p a_h 0\n",
    );
    std::fs::write(dir.join("library.spice"), spice).unwrap();
    let path = dir.join("library.json");
    let json = std::fs::read_to_string(&path).unwrap();
    let json = json
        .replace("\"cell\": \"r4lal2w", "\"cell\": \"ext")
        .replace(
            "\"cell\": \"ext_buf\"",
            "\"cell\": \"ext_buf\", \"ports\": {\"a_h\": \"IN_P\"}",
        );
    std::fs::write(&path, json).unwrap();
    path
}

#[test]
fn external_library_with_other_names_drops_in_and_bad_libraries_fail() {
    let dir = Scratch::new("cell-library");
    let manifest = renamed_library(&dir.0);
    let ext = CellLibrary::load(&manifest).unwrap();
    let b = build(&MAJ, &ext);
    b.verdict().unwrap();
    let file = read_gds(&b.gds, DBU).unwrap();
    assert!(file.cells.contains_key("ext_buf") && !file.cells.contains_key("r4lal2w_buf"));
    assert!(b.spice.contains("pmos_3p3 w=0.900u") && !b.spice.contains("pmos_3p3 w=1.000u"));

    let good: BTreeMap<&str, Vec<u8>> = ["library.json", "library.spice"]
        .into_iter()
        .map(|f| (f, std::fs::read(dir.0.join(f)).unwrap()))
        .collect();
    let broken = |file: &str, from: &str, to: &str| {
        let text = String::from_utf8(good[file].clone()).unwrap();
        assert!(text.contains(from), "{from}");
        std::fs::write(dir.0.join(file), text.replacen(from, to, 1)).unwrap();
        let err = CellLibrary::load(&manifest).unwrap_err();
        std::fs::write(dir.0.join(file), &good[file]).unwrap();
        err
    };
    let schema = broken("library.json", "cell_library.v1", "cell_library.v9");
    assert!(schema.contains("schema"), "{schema}");
    let role = broken("library.json", "r4lal2w_mux", "r4lal2w_buf");
    assert!(role.contains("ext_mux"), "{role}");
    let port = broken("library.json", "\"IN_P\"", "\"a_l\"");
    assert!(port.contains("ext_buf"), "{port}");
    let size = broken("library.spice", "w=0.500u", "w=0.600u");
    assert!(size.contains("LVS"), "{size}");
}

#[test]
fn external_library_rejects_reordered_ports_multiplicity_and_wrong_units() {
    let dir = Scratch::new("cell-library-guards");
    CellLibrary::builtin().unwrap().export(&dir.0).unwrap();
    let manifest = dir.0.join("library.json");
    CellLibrary::load(&manifest).unwrap();
    let (spice, gds) = (dir.0.join("library.spice"), dir.0.join("library.gds"));
    let text = std::fs::read_to_string(&spice).unwrap();
    let load_with = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        std::fs::write(&spice, text.replacen(from, to, 1)).unwrap();
        let err = CellLibrary::load(&manifest).unwrap_err();
        std::fs::write(&spice, &text).unwrap();
        err
    };
    let order = load_with(
        ".subckt r4lal2w_cnot c_h c_l t_h t_l",
        ".subckt r4lal2w_cnot t_h t_l c_h c_l",
    );
    assert!(order.contains("port order"), "{order}");
    let double = load_with("nmos_3p3 w=0.500u", "nmos_3p3 m=2 w=0.500u");
    assert!(double.contains("LVS device count"), "{double}");

    let bytes = std::fs::read(&gds).unwrap();
    let units = bytes.windows(4).position(|w| w == [0, 20, 3, 5]).unwrap() + 4;
    let halve = |b: &mut [u8]| {
        let mantissa = u64::from_be_bytes(b.try_into().unwrap()) & ((1 << 56) - 1);
        b[1..].copy_from_slice(&(mantissa / 2).to_be_bytes()[1..]);
    };
    let mut second = bytes.clone();
    halve(&mut second[units + 8..units + 16]);
    std::fs::write(&gds, &second).unwrap();
    let err = CellLibrary::load(&manifest).unwrap_err();
    assert!(err.contains("UNITS are inconsistent"), "{err}");
    let mut both = second;
    halve(&mut both[units..units + 8]);
    std::fs::write(&gds, &both).unwrap();
    assert!(CellLibrary::load(&manifest).is_err());
}

#[test]
fn engine1_payloads_drive_signoff_and_bad_input_fails_closed() {
    let entry = |name: &str, r: f64, c: f64, e: f64| {
        format!(
            r#"{{"name":"{name}","r_on_ohm":{r},"c_eff_f":{c},"e_adiab_j":{e},"e_leak_j":1e-17,"e_nonadiab_j":5e-16,"phase_err_deg":0.0,"spice_ref_err_pct":0.1,"ledger_residual_pct":0.1}}"#
        )
    };
    let payload = |corner: &str, temp: f64, r: f64| {
        let cells = [
            entry("buf", 24_000.0 * r, 1.9e-14, 1e-16),
            entry("cnot", 32_000.0 * r, 4.8e-14, 1.5e-16),
            entry("toffoli", 39_000.0 * r, 7.5e-14, 2.4e-16),
        ];
        format!(
            r#"{{"schema_version":"recant.asta_char.v1","pdk":"gf180mcu_5lm_9k","corner":"{corner}","temp_c":{temp},"vdd_v":1.9,"f_clk_hz":1e6,"t_ramp_s":2.5e-7,"waveform":"trapezoid","scope":"full_cell","cells":[{}]}}"#,
            cells.join(",")
        )
    };
    let files = [
        payload("TT", 27.0, 1.0),
        payload("SS", -40.0, 1.4),
        payload("FF", 125.0, 0.8),
    ];
    let lib = CellLibrary::builtin().unwrap();
    let strict = SignoffSetup::from_engine1(&files).unwrap();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-netlist/kernels/adder4.rc"
    );
    let module = parse_module(path.as_ref(), ADDER.text).unwrap();
    let circuit = synthesize_module(&module, ADDER.width, &[]).unwrap();
    let unfused = lower_rev_circuit_r4lal(&circuit, ADDER.name).unwrap();
    let b = compile_netlist(unfused, lib, &strict).unwrap();
    b.verdict().unwrap();
    assert!(b.asta.provenance.starts_with("[S] ENGINE1_JSON"));
    let missing = compile_rc(&MAJ, lib, &strict).unwrap_err();
    assert!(missing.contains("missing char table"), "{missing}");
    let hybrid = SignoffSetup::from_engine1(&files[..1]).unwrap();
    let b = compile_rc(&MAJ, lib, &hybrid).unwrap();
    assert!(b.asta.provenance.contains("HYBRID"));
    assert!(SignoffSetup::from_engine1(&["{}".to_string()]).is_err());
    let empty = Source {
        text: "a b\n\nprocedure main\n  skip",
        ..ADDER
    };
    assert!(compile_rc(&empty, lib, &hybrid).is_err());
}

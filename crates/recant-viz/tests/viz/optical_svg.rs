use std::f64::consts::{FRAC_PI_2, PI};

use recant_viz::optical_svg::{
    CROSSING_LOSS_DB, MZI_LOSS_DB, MZI_PITCH_CM, OPTICAL_SVG_JSON_SCHEMA, OpticalColumn,
    OpticalMeshSpec, OpticalMeshSummary, OpticalMziCell, OpticalMziKind, WAVEGUIDE_LOSS_DB_PER_CM,
    WaveguideRole, WaveguideTrack, layout_mesh, mesh_from_source, render_diagram, render_json,
    render_svg,
};

use crate::expect;
use crate::xml::parse;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");

pub(crate) fn assert_json_valid(raw: &str) {
    struct JsonParser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> JsonParser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }

        fn parse_value(&mut self) -> Result<(), String> {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                return Err("unexpected eof".into());
            }
            match self.bytes[self.pos] {
                b'{' => self.parse_object(),
                b'[' => self.parse_array(),
                b'"' => self.parse_string(),
                b't' => self.expect_lit(b"true"),
                b'f' => self.expect_lit(b"false"),
                b'n' => self.expect_lit(b"null"),
                b'-' | b'0'..=b'9' => self.parse_number(),
                ch => Err(format!("unexpected byte {} at {}", ch as char, self.pos)),
            }
        }

        fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
            if self.bytes[self.pos..].starts_with(lit) {
                self.pos += lit.len();
                Ok(())
            } else {
                Err(format!("expected literal at {}", self.pos))
            }
        }

        fn parse_string(&mut self) -> Result<(), String> {
            self.pos += 1;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                self.pos += 1;
                if b == b'"' {
                    return Ok(());
                }
                if b == b'\\' {
                    if self.pos >= self.bytes.len() {
                        return Err("dangling escape".into());
                    }
                    let esc = self.bytes[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            if self.pos + 4 > self.bytes.len()
                                || !self.bytes[self.pos..self.pos + 4]
                                    .iter()
                                    .all(|c| c.is_ascii_hexdigit())
                            {
                                return Err("bad unicode escape".into());
                            }
                            self.pos += 4;
                        }
                        _ => return Err(format!("bad escape {}", esc as char)),
                    }
                } else if b < 0x20 {
                    return Err(format!("unescaped control byte {b:#x}"));
                }
            }
            Err("unterminated string".into())
        }

        fn parse_number(&mut self) -> Result<(), String> {
            if self.bytes[self.pos] == b'-' {
                self.pos += 1;
            }
            let start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == start {
                return Err("empty number".into());
            }
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
                self.pos += 1;
                let frac = self.pos;
                while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                if self.pos == frac {
                    return Err("empty fraction".into());
                }
            }
            Ok(())
        }

        fn parse_array(&mut self) -> Result<(), String> {
            self.pos += 1;
            self.skip_ws();
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b']' {
                self.pos += 1;
                return Ok(());
            }
            loop {
                self.parse_value()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() {
                    return Err("unterminated array".into());
                }
                match self.bytes[self.pos] {
                    b',' => self.pos += 1,
                    b']' => {
                        self.pos += 1;
                        return Ok(());
                    }
                    ch => return Err(format!("expected , or ] got {}", ch as char)),
                }
            }
        }

        fn parse_object(&mut self) -> Result<(), String> {
            self.pos += 1;
            self.skip_ws();
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b'}' {
                self.pos += 1;
                return Ok(());
            }
            loop {
                self.skip_ws();
                if self.pos >= self.bytes.len() || self.bytes[self.pos] != b'"' {
                    return Err("expected object key".into());
                }
                self.parse_string()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() || self.bytes[self.pos] != b':' {
                    return Err("expected colon".into());
                }
                self.pos += 1;
                self.parse_value()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() {
                    return Err("unterminated object".into());
                }
                match self.bytes[self.pos] {
                    b',' => self.pos += 1,
                    b'}' => {
                        self.pos += 1;
                        return Ok(());
                    }
                    ch => return Err(format!("expected , or }} got {}", ch as char)),
                }
            }
        }
    }

    let mut p = JsonParser {
        bytes: raw.as_bytes(),
        pos: 0,
    };
    p.parse_value().unwrap_or_else(|e| panic!("{e}: {raw}"));
    p.skip_ws();
    assert_eq!(p.pos, raw.len(), "trailing bytes after JSON");
}

pub(crate) fn assert_no_overlap_in_same_column(spec: &OpticalMeshSpec) {
    let laid = layout_mesh(spec).expect("layout");
    let mut items: Vec<(usize, f64, f64, f64, f64, String)> = Vec::new();
    for m in &laid.mzis {
        let y0 = m.rail_a_y.min(m.y);
        let y1 = m.rail_b_y.max(m.y + m.height);
        items.push((
            m.column,
            m.x,
            y0,
            m.x + m.width,
            y1,
            format!("mzi#{}", m.index),
        ));
    }
    for a in &laid.absorbers {
        items.push((
            a.column,
            a.x,
            a.y,
            a.x + a.width,
            a.y + a.height,
            format!("abs#{}", a.bit),
        ));
    }
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let a = &items[i];
            let b = &items[j];
            if a.0 != b.0 {
                continue;
            }
            let x_sep = a.3 <= b.1 || b.3 <= a.1;
            let y_sep = a.4 <= b.2 || b.4 <= a.2;
            assert!(
                x_sep || y_sep,
                "overlapping items in col {}: {} ({:.1},{:.1}..{:.1},{:.1}) vs {} ({:.1},{:.1}..{:.1},{:.1})",
                a.0,
                a.5,
                a.1,
                a.2,
                a.3,
                a.4,
                b.5,
                b.1,
                b.2,
                b.3,
                b.4
            );
        }
    }
}

#[test]
fn real_recant_kernels_render_valid_deterministic_svg_and_json() {
    let toffoli_src = "a b c\n\nprocedure main\n  c ^= a & b\n";
    let tof_spec = mesh_from_source("toffoli4", toffoli_src, 4, &[]).expect("toffoli4");
    assert!(tof_spec.is_zero_garbage());
    assert_eq!(tof_spec.summary.waveguide_count, 24);
    assert_eq!(tof_spec.summary.data_waveguides, 24);
    assert_eq!(tof_spec.summary.ancilla_waveguides, 0);
    assert_eq!(tof_spec.summary.mzi_count, 20);
    assert_eq!(tof_spec.summary.optical_depth, 4);
    let tof_a = render_diagram(&tof_spec).expect("render a");
    let tof_b = render_diagram(&tof_spec).expect("render b");
    assert_eq!(
        tof_a, tof_b,
        "diagram output must be byte-for-byte deterministic"
    );
    assert_eq!(tof_a.svg, render_svg(&tof_spec).expect("svg"));
    assert_eq!(tof_a.json, render_json(&tof_spec).expect("json"));
    assert_no_overlap_in_same_column(&tof_spec);
    assert_json_valid(&tof_a.json);
    assert!(tof_a.json.contains(OPTICAL_SVG_JSON_SCHEMA));
    assert!(tof_a.json.contains("\"zero_garbage\":true"));
    assert!(tof_a.svg.contains("θ=π/2, φ=0"));
    assert!(tof_a.svg.contains("θ=-π/2, φ=0"));
    assert!(tof_a.svg.contains("θ=π, φ=0"));
    assert!(tof_a.svg.contains("ZERO GARBAGE"));

    let tof_root = parse(&tof_a.svg).expect("strict XML");
    assert_eq!(tof_root.name, "svg");
    assert_eq!(tof_root.attr("data-view"), Some("optical-mzi"));
    assert_eq!(tof_root.attr("data-mzis"), Some("20"));
    assert_eq!(tof_root.attr("data-optical-depth"), Some("4"));
    assert_eq!(tof_root.attr("data-zero-garbage"), Some("true"));
    assert!(!tof_a.svg.contains("url("));
    let tof_cells: Vec<_> = tof_root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("class") == Some("mzi-cell"))
        .collect();
    assert_eq!(tof_cells.len(), 20);
    for cell in tof_cells {
        let theta: f64 = cell.attr("data-theta").unwrap().parse().unwrap();
        let phi: f64 = cell.attr("data-phi").unwrap().parse().unwrap();
        assert_eq!(phi, 0.0);
        match cell.attr("data-kind").unwrap() {
            "toffoli_v" => assert!((theta - FRAC_PI_2).abs() < 1e-12),
            "toffoli_vdag" => assert!((theta + FRAC_PI_2).abs() < 1e-12),
            "toffoli_cnot" => assert!((theta - PI).abs() < 1e-12),
            other => panic!("unexpected toffoli4 MZI kind {other}"),
        }
    }

    let data = expect::data(&tof_root);
    assert_eq!(
        data[&("mzi_count".to_string(), 0)].parse::<f64>().unwrap(),
        20.0
    );
    assert_eq!(
        data[&("optical_depth".to_string(), 0)]
            .parse::<f64>()
            .unwrap(),
        4.0
    );
    assert_eq!(
        data[&("insertion_loss_db".to_string(), 0)]
            .parse::<f64>()
            .unwrap()
            .to_bits(),
        tof_spec.summary.insertion_loss_db.to_bits()
    );

    let swap_anc_src = "x y anc out\n\nprocedure main\n  x <=> y;\n  anc ^= x & y;\n  out ^= anc;\n  anc ^= x & y\n";
    let swap_spec = mesh_from_source("swap_anc", swap_anc_src, 2, &["anc"]).expect("swap_anc");
    assert!(swap_spec.is_zero_garbage());
    assert!(swap_spec.summary.data_waveguides > 0);
    assert!(swap_spec.summary.ancilla_waveguides > 0);
    assert!(swap_spec.summary.crossing_count > 0);
    let swap_diag = render_diagram(&swap_spec).expect("swap render");
    assert_no_overlap_in_same_column(&swap_spec);
    assert_json_valid(&swap_diag.json);
    assert!(!swap_diag.layout.crossings.is_empty());

    let swap_root = parse(&swap_diag.svg).expect("swap strict XML");
    let lines = swap_root.find("line");
    assert!(
        lines.iter().any(|l| l.attr("data-role") == Some("data")),
        "missing data waveguide lines"
    );
    assert!(
        lines.iter().any(|l| l.attr("data-role") == Some("ancilla")),
        "missing ancilla waveguide lines"
    );
    assert!(
        swap_root
            .find("g")
            .iter()
            .any(|g| g.attr("class") == Some("mzi-crossing")),
        "missing swap crossing markers"
    );

    let qr_spec = mesh_from_source("chacha_quarter_round", CHACHA_QR, 4, &[]).expect("chacha");
    assert!(qr_spec.is_zero_garbage());
    assert!(qr_spec.summary.mzi_count > 50);
    assert!(qr_spec.summary.crossing_count > 0);
    assert!(qr_spec.summary.insertion_loss_db > 0.0);
    let qr_diag = render_diagram(&qr_spec).expect("chacha render");
    assert_eq!(qr_diag, render_diagram(&qr_spec).expect("chacha repeat"));
    assert_json_valid(&qr_diag.json);
    let qr_root = parse(&qr_diag.svg).expect("chacha strict XML");
    assert_eq!(qr_root.attr("data-mesh"), Some("chacha_quarter_round"));
}

#[test]
fn burn_kernel_renders_oeo_absorbers_and_nonzero_garbage_badge() {
    let burn_src = "a b\n\nprocedure main\n  b += a;\n  burn a\n";
    let spec = mesh_from_source("burn_add", burn_src, 2, &[]).expect("burn_add");
    assert!(!spec.is_zero_garbage());
    assert_eq!(spec.summary.oeo_absorptions, 2);
    assert_eq!(spec.summary.garbage_bits, 2);
    let diag = render_diagram(&spec).expect("burn render");
    assert_no_overlap_in_same_column(&spec);
    assert_json_valid(&diag.json);
    assert!(diag.json.contains("\"zero_garbage\":false"));
    assert_eq!(diag.layout.absorbers.len(), 2);

    let root = parse(&diag.svg).expect("burn strict XML");
    assert_eq!(root.attr("data-zero-garbage"), Some("false"));
    let badges: Vec<_> = root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("class") == Some("mzi-badge"))
        .collect();
    assert_eq!(badges.len(), 1);
    assert_eq!(badges[0].attr("data-garbage"), Some("nonzero"));
    assert!(badges[0].all_text().contains("O-E-O BURN"));
    let oeos: Vec<_> = root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("class") == Some("mzi-oeo"))
        .collect();
    assert_eq!(oeos.len(), 2);
}

#[test]
fn parses_recant_netlist_clements_mesh_format_and_renders_fredkin_crossings() {
    let depth = 3usize;
    let crossings = 2usize;
    let prop = (depth as f64) * MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM;
    let loss = (depth as f64) * MZI_LOSS_DB + (crossings as f64) * CROSSING_LOSS_DB + prop;
    let netlist_text = format!(
        "clements_mesh fredkin_demo
width 1 waveguides 8 data_waveguides 6 ancilla_waveguides 2 mzis 5 phase_shifters 10 optical_depth {depth} crossings {crossings} insertion_loss_db {loss:.6} garbage_bits 0 oeo_absorptions 0
column 0 mzis=1 absorbers=0 crossings=0
  mzi not rails=(0,1) ctrl=none theta={PI:.9} phi=0.000000000
column 1 mzis=2 absorbers=0 crossings=2
  mzi fredkin rails=(2,4) ctrl=0 theta={PI:.9} phi=0.000000000
  mzi fredkin rails=(3,5) ctrl=0 theta={PI:.9} phi=0.000000000
column 2 mzis=2 absorbers=0 crossings=0
  mzi toffoli_v rails=(6,7) ctrl=2 theta={FRAC_PI_2:.9} phi=0.785398163
  mzi cnot rails=(2,3) ctrl=0 theta={PI:.9} phi=0.000000000
"
    );
    let spec = OpticalMeshSpec::parse_mesh_netlist(&netlist_text).expect("parse netlist");
    assert_eq!(spec.name, "fredkin_demo");
    assert!(spec.is_zero_garbage());
    assert_eq!(spec.summary.data_waveguides, 6);
    assert_eq!(spec.summary.ancilla_waveguides, 2);
    assert_eq!(spec.summary.mzi_count, 5);
    assert_eq!(spec.columns.len(), 3);
    assert_no_overlap_in_same_column(&spec);

    let diag = render_diagram(&spec).expect("fredkin render");
    assert_json_valid(&diag.json);
    assert!(diag.svg.contains("CSWAP"));
    assert!(diag.svg.contains("θ=π/2, φ=π/4"));
    let root = parse(&diag.svg).expect("fredkin strict XML");
    let fred_cells: Vec<_> = root
        .find("g")
        .into_iter()
        .filter(|g| g.attr("data-kind") == Some("fredkin"))
        .collect();
    assert_eq!(fred_cells.len(), 2);
    for c in fred_cells {
        assert_eq!(c.attr("data-control"), Some("0"));
    }
}

#[test]
fn xml_and_json_escaping_handles_hostile_names_and_labels() {
    let spec = OpticalMeshSpec {
        name: "mesh<script>&\"'\\n\t".to_string(),
        width: 1,
        waveguides: vec![
            WaveguideTrack {
                rail: 0,
                bit: 0,
                rail_in_bit: 0,
                role: WaveguideRole::Data,
                label: "a<&>\"'|0>".to_string(),
            },
            WaveguideTrack {
                rail: 1,
                bit: 0,
                rail_in_bit: 1,
                role: WaveguideRole::Data,
                label: "a<&>\"'|1>".to_string(),
            },
        ],
        columns: vec![OpticalColumn {
            index: 0,
            mzis: vec![OpticalMziCell {
                column: 0,
                rail_a: 0,
                rail_b: 1,
                control: None,
                theta: PI,
                phi: 0.0,
                kind: OpticalMziKind::Not,
            }],
            absorbers: Vec::new(),
            crossings: 0,
        }],
        summary: OpticalMeshSummary {
            waveguide_count: 2,
            data_waveguides: 2,
            ancilla_waveguides: 0,
            mzi_count: 1,
            phase_shifter_count: 2,
            optical_depth: 1,
            crossing_count: 0,
            waveguide_propagation_db: MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM,
            insertion_loss_db: MZI_LOSS_DB + MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM,
            garbage_bits: 0,
            oeo_absorptions: 0,
        },
    };
    let diag = render_diagram(&spec).expect("hostile render");
    let root = parse(&diag.svg).expect("strict XML accepts escaped hostile strings");
    assert_eq!(root.attr("data-mesh"), Some(spec.name.as_str()));
    assert!(!diag.svg.contains("<script>"));
    assert_json_valid(&diag.json);
    assert!(!diag.json.contains("<script>"));
    assert!(diag.json.contains("\\u003cscript\\u003e"));
    assert!(diag.json.contains("\\u0026"));
}

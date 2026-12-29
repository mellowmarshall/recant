#![doc = "Checked cell libraries: built-in R4LAL-2W cells and external JSON + SPICE + GDS libraries."]

use std::collections::BTreeMap;
use std::path::Path;

use recant_netlist::asta_json::{JsonVal, parse_json_object, req_str};
use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_spice::{emit_r4lal_subckt_library, emit_r4lal_top_subckt};

use crate::gds::{GdsCell, HierarchicalGds, write_hierarchical};
use crate::gf180_rules::Gf180Rules;
use crate::r4lal::cellgen::{CORE_NAME, PinPlan, STUB_NAME, generate, generate_stub};
use crate::r4lal::drc;
use crate::r4lal::extract::{Junction, METAL, extract};
use crate::r4lal::gds_in::{GdsFile, GdsStruct, read_gds};
use crate::r4lal::lvs;
use crate::r4lal::maze::Node;
use crate::r4lal::region::{BoolOp, area, boolean, covers, grow, overlaps};
use crate::r4lal::spice_in::{FetNet, SpiceLib};
use crate::r4lal::tech::Tech;
use crate::shapes::{Layout, Rect};

#[doc = "Schema identifier of an external cell-library manifest."]
pub const LIBRARY_SCHEMA: &str = "recant.cell_library.v1";
const STUB_SPICE: &str = ".subckt r4lal2w_gals_stub d_h d_l vss\n.ends r4lal2w_gals_stub\n";
const LIBRARY_PDK: &str = "gf180mcu_5lm_9k";

#[derive(Clone, Debug)]
pub(crate) struct PinShape {
    pub(crate) l: usize,
    pub(crate) rect: Rect,
    pub(crate) node: Node,
}

#[derive(Clone, Debug)]
pub(crate) struct LibCell {
    pub(crate) name: String,
    pub(crate) cols: i64,
    pub(crate) rows: i64,
    pub(crate) shapes: GdsStruct,
    pub(crate) canonical_ports: Vec<String>,
    pub(crate) port_net: BTreeMap<String, usize>,
    wrapper: String,
    pub(crate) pins: BTreeMap<String, Vec<PinShape>>,
    pub(crate) occupied: Vec<Node>,
    pub(crate) graph: FetNet,
    pub(crate) junctions: Vec<[Junction; 2]>,
    pub(crate) net_cap_f: Vec<f64>,
}

impl LibCell {
    pub(crate) fn pin(&self, port: &str, row: Option<i64>) -> Result<&PinShape, String> {
        let shapes = self.pins.get(port).map_or(&[][..], Vec::as_slice);
        shapes
            .iter()
            .find(|p| row.is_none_or(|r| i64::from(p.node.y) == r))
            .ok_or_else(|| format!("cell {} has no usable pin {port:?}", self.name))
    }
}

#[doc = "A DRC-clean and LVS-clean cell library, keyed by canonical R4LAL-2W cell names."]
#[derive(Clone, Debug)]
pub struct CellLibrary {
    #[doc = "Library name."]
    pub name: String,
    pub(crate) tech: Tech,
    pub(crate) cells: BTreeMap<String, LibCell>,
    gds: Vec<u8>,
    spice: String,
}

struct CellSpec {
    role: String,
    cell: String,
    ports: BTreeMap<String, String>,
}

fn canonical_roles() -> Vec<String> {
    let kinds = R4lalCellKind::ALL.iter().map(|k| k.cell_name().to_string());
    kinds
        .chain([CORE_NAME.to_string(), STUB_NAME.to_string()])
        .collect()
}

fn canonical_ports(role: &str) -> Result<Vec<String>, String> {
    let text = format!("{}{STUB_SPICE}", emit_r4lal_subckt_library());
    Ok(SpiceLib::parse(&text)?.ports(role)?.to_vec())
}

fn occupied_nodes(t: &Tech, shapes: &GdsStruct, cols: i64, rows: i64) -> Vec<Node> {
    let mut out = Vec::new();
    for l in 0..4 {
        let reach = t.wire_half + t.metal_space(l) - 1;
        for (_, r) in shapes.rects.iter().filter(|(k, _)| *k == t.metal(l)) {
            let z = grow(r, reach);
            let lo = |v: i64| (v - t.pitch / 2 + t.pitch - 1).div_euclid(t.pitch).max(0);
            let hi = |v: i64, n: i64| (v - t.pitch / 2).div_euclid(t.pitch).min(n - 1);
            for x in lo(z.x0)..=hi(z.x1, cols) {
                for y in lo(z.y0)..=hi(z.y1, rows) {
                    out.push(Node::new(l, x, y));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn pins_of(
    t: &Tech,
    shapes: &GdsStruct,
    spec: &CellSpec,
    width: i64,
) -> Result<BTreeMap<String, Vec<PinShape>>, String> {
    let mut pins: BTreeMap<String, Vec<PinShape>> = BTreeMap::new();
    for label in &shapes.labels {
        let Some(l) = (0..5).find(|&l| t.pin_layer(l) == label.layer) else {
            continue;
        };
        let text = label.text.to_ascii_lowercase();
        let canon = spec.ports.iter().find(|(_, ext)| **ext == text);
        let Some((canon, _)) = canon else { continue };
        let (x, y) = (label.x.div_euclid(t.pitch), label.y.div_euclid(t.pitch));
        let pad = t.wire((x, y), (x, y));
        let on: Vec<Rect> = shapes
            .rects
            .iter()
            .filter(|(k, r)| *k == t.metal(l) && overlaps(r, &pad))
            .map(|(_, r)| *r)
            .collect();
        if (t.at(x), t.at(y)) != (label.x, label.y) || !covers(&on, &pad) {
            return Err(format!(
                "pin {text:?} of cell {} is not a full pad on the {} du routing grid",
                spec.cell, t.pitch
            ));
        }
        let through = on.iter().find(|r| r.x0 <= 0 && r.x1 >= width);
        pins.entry(canon.clone()).or_default().push(PinShape {
            l,
            rect: through.copied().unwrap_or(pad),
            node: Node::new(l, x, y),
        });
    }
    Ok(pins)
}

#[doc = "Subcircuit giving a renamed cell its canonical name and port order; a cell that keeps its canonical name must keep that order."]
fn wrap(spec: &CellSpec, spice: &SpiceLib) -> Result<String, String> {
    let mut pins = Vec::new();
    for ext in spice.ports(&spec.cell)? {
        let canon = spec.ports.iter().find(|(_, e)| *e == ext);
        let (canon, _) = canon
            .ok_or_else(|| format!("cell {} port {ext:?} maps to no R4LAL-2W port", spec.cell))?;
        pins.push(canon.as_str());
    }
    let canonical = canonical_ports(&spec.role)?;
    if pins.len() != canonical.len() || canonical.iter().any(|p| !pins.contains(&p.as_str())) {
        return Err(format!("cell {} ports {pins:?} are incomplete", spec.cell));
    }
    if spec.cell == spec.role {
        return if pins == canonical {
            Ok(String::new())
        } else {
            Err(format!(
                "cell {} port order {pins:?} differs from the R4LAL-2W order {canonical:?}",
                spec.cell
            ))
        };
    }
    Ok(format!(
        ".subckt {} {}\nX1 {} {}\n.ends {}\n",
        spec.role,
        canonical.join(" "),
        pins.join(" "),
        spec.cell,
        spec.role
    ))
}

fn load_cell(
    t: &Tech,
    gds: &GdsFile,
    spice: &SpiceLib,
    spec: &CellSpec,
) -> Result<LibCell, String> {
    let name = &spec.cell;
    let mut shapes = gds.flatten(name)?;
    shapes.labels = gds.cell(name)?.labels.clone();
    let outline = shapes
        .rects
        .iter()
        .find(|(l, _)| *l == t.rules.layers.boundary)
        .map(|(_, r)| *r)
        .ok_or_else(|| format!("cell {name} has no boundary"))?;
    let on_grid = outline.w() % t.pitch == 0 && outline.h() % t.pitch == 0;
    if (outline.x0, outline.y0) != (0, 0) || !on_grid {
        return Err(format!("cell {name} outline is not on the routing grid"));
    }
    if let Some(v) = drc::check(t, &shapes).first() {
        return Err(format!("cell {name} fails DRC {}: {}", v.rule, v.detail));
    }
    let got = extract(t, &shapes)?;
    if let Some(issue) = got.issues.first() {
        return Err(format!("cell {name} extraction: {issue}"));
    }
    let want = spice.flatten(name)?;
    let map = lvs::compare(&got.graph, &want).map_err(|e| format!("cell {name}: {e}"))?;
    let pins = pins_of(t, &shapes, spec, outline.w())?;
    let mut graph = got.graph;
    for (n, &m) in graph.nets.iter_mut().zip(&map) {
        *n = want.nets[m].replace('.', "_");
    }
    let mut net_cap_f = vec![0.0; graph.nets.len()];
    for l in 0..4 {
        let held: Vec<Rect> = pins
            .values()
            .flatten()
            .filter(|p| p.l == l)
            .map(|p| p.rect)
            .collect();
        let mut by_net: BTreeMap<usize, Vec<Rect>> = BTreeMap::new();
        let wires = got.wires.rects[METAL + l].iter();
        for (r, &n) in wires.zip(&got.wires.net[METAL + l]) {
            by_net.entry(n).or_default().push(*r);
        }
        for (n, rects) in by_net {
            let own = area(&boolean(&rects, &held, BoolOp::AndNot));
            let um = t.rules.um(1) * own as f64 / (2 * t.wire_half) as f64;
            net_cap_f[n] += um * t.cap_f_per_um(l);
        }
    }
    let (cols, rows) = (outline.w() / t.pitch, outline.h() / t.pitch);
    let wrapper = wrap(spec, spice)?;
    let canonical_ports = canonical_ports(&spec.role)?;
    let mut port_net = BTreeMap::new();
    for p in &canonical_ports {
        let ext = &spec.ports[p];
        let net = graph.ports.iter().find(|(q, _)| q == ext);
        let Some((_, n)) = net.filter(|_| pins.contains_key(p)) else {
            return Err(format!("cell {name} does not label port {p:?}"));
        };
        port_net.insert(p.clone(), *n);
    }
    Ok(LibCell {
        name: name.clone(),
        cols,
        rows,
        occupied: occupied_nodes(t, &shapes, cols, rows),
        shapes,
        canonical_ports,
        port_net,
        wrapper,
        pins,
        graph,
        junctions: got.junctions,
        net_cap_f,
    })
}

impl CellLibrary {
    fn assemble(
        name: &str,
        gds: Vec<u8>,
        spice: String,
        specs: &[CellSpec],
    ) -> Result<Self, String> {
        let tech = Tech::new(Gf180Rules::gf180mcu_5lm_9k())?;
        let file = read_gds(&gds, tech.rules.dbu)?;
        let subckts = SpiceLib::parse(&spice)?;
        let mut cells = BTreeMap::new();
        for spec in specs {
            let cell = load_cell(&tech, &file, &subckts, spec)?;
            if cells.insert(spec.role.clone(), cell).is_some() {
                return Err(format!("cell role {} is given twice", spec.role));
            }
        }
        let lib = Self {
            name: name.to_string(),
            tech,
            cells,
            gds,
            spice,
        };
        lib.check_row_template()?;
        Ok(lib)
    }

    fn check_row_template(&self) -> Result<(), String> {
        let missing = canonical_roles()
            .into_iter()
            .find(|r| !self.cells.contains_key(r));
        if let Some(role) = missing {
            return Err(format!("cell library {} has no {role}", self.name));
        }
        let buf = &self.cells[R4lalCellKind::Buf.cell_name()];
        let row = |c: &LibCell, p: &str| c.pin(p, None).map(|s| (s.l, s.node.y));
        for kind in R4lalCellKind::ALL {
            let c = &self.cells[kind.cell_name()];
            for p in ["vss", "vdd", "phi_prev", "phi_cur"] {
                if c.rows != buf.rows || row(c, p)? != row(buf, p)? {
                    return Err(format!("cell {} breaks the row template at {p}", c.name));
                }
            }
        }
        let core = &self.cells[CORE_NAME];
        if core.rows != buf.rows || row(core, "phi")? != row(buf, "phi_cur")? {
            return Err("keeper cell breaks the row template".into());
        }
        Ok(())
    }

    fn build() -> Result<Self, String> {
        let tech = Tech::new(Gf180Rules::gf180mcu_5lm_9k())?;
        let spice = format!("{}{STUB_SPICE}", emit_r4lal_subckt_library());
        let subckts = SpiceLib::parse(&spice)?;
        let mut cells = Vec::new();
        for role in canonical_roles() {
            if role == STUB_NAME {
                cells.push(generate_stub(&tech));
                continue;
            }
            let ports = subckts.ports(&role)?;
            let signals: Vec<String> = ports
                .iter()
                .filter(|p| !p.starts_with("phi") && !p.starts_with('v'))
                .cloned()
                .collect();
            let plan = if role == CORE_NAME {
                PinPlan {
                    bottom: signals.clone(),
                    top: signals,
                }
            } else {
                let (a, b) = signals.split_at(signals.len() / 2);
                PinPlan {
                    bottom: a.to_vec(),
                    top: b.to_vec(),
                }
            };
            cells.push(generate(&tech, &role, &subckts.flatten(&role)?, &plan)?);
        }
        let hier = HierarchicalGds {
            top: CORE_NAME.to_string(),
            cells,
        };
        let gds = write_hierarchical(&hier, tech.rules.dbu)?;
        let mut specs = Vec::new();
        for role in canonical_roles() {
            let ports = canonical_ports(&role)?;
            specs.push(CellSpec {
                cell: role.clone(),
                role,
                ports: ports.into_iter().map(|p| (p.clone(), p)).collect(),
            });
        }
        Self::assemble("r4lal2w_gf180mcu_3v3", gds, spice, &specs)
    }

    #[doc = "The built-in public R4LAL-2W GF180MCU 3.3 V library, generated and checked once per process."]
    pub fn builtin() -> Result<&'static Self, String> {
        static LIB: recant_meter::Once<Result<CellLibrary, String>> = recant_meter::Once::new();
        LIB.get_or_init(Self::build).as_ref().map_err(Clone::clone)
    }

    #[doc = "Load an external library from its JSON manifest, running the same DRC and LVS checks on every cell."]
    pub fn load(manifest: &Path) -> Result<Self, String> {
        let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        let text = String::from_utf8(read(manifest)?).map_err(|_| "manifest is not UTF-8")?;
        let obj = parse_json_object(&text)?;
        let schema = req_str(&obj, "schema_version")?;
        if schema != LIBRARY_SCHEMA {
            return Err(format!("unsupported cell-library schema {schema:?}"));
        }
        if req_str(&obj, "pdk")? != LIBRARY_PDK {
            return Err(format!("cell library must target {LIBRARY_PDK}"));
        }
        let dir = manifest.parent().unwrap_or(Path::new("."));
        let gds = read(&dir.join(req_str(&obj, "gds")?))?;
        let spice = String::from_utf8(read(&dir.join(req_str(&obj, "spice")?))?)
            .map_err(|_| "library SPICE is not UTF-8")?;
        let Some(JsonVal::Arr(items)) = obj.get("cells") else {
            return Err("cell-library manifest needs a cells array".into());
        };
        let mut specs = Vec::new();
        for item in items {
            let JsonVal::Obj(c) = item else {
                return Err("cell-library entry is not an object".into());
            };
            let role = req_str(c, "kind")?.to_string();
            let mut ports: BTreeMap<String, String> = canonical_ports(&role)?
                .into_iter()
                .map(|p| (p.clone(), p))
                .collect();
            if let Some(JsonVal::Obj(renames)) = c.get("ports") {
                for port in renames.keys() {
                    let ext = req_str(renames, port)?.to_ascii_lowercase();
                    let slot = ports.get_mut(port);
                    *slot.ok_or_else(|| format!("{role} has no port {port:?}"))? = ext;
                }
            }
            specs.push(CellSpec {
                role,
                cell: req_str(c, "cell")?.to_ascii_lowercase(),
                ports,
            });
        }
        Self::assemble(req_str(&obj, "name")?, gds, spice, &specs)
    }

    #[doc = "Transistor-level schematic of `net` built from this library's own SPICE."]
    pub(crate) fn schematic(&self, net: &R4lalNetlist, name: &str) -> String {
        let mut out = format!("{}\n", self.spice);
        out.extend(self.cells.values().map(|c| c.wrapper.as_str()));
        out.push_str(&emit_r4lal_top_subckt(net, name));
        out
    }

    pub(crate) fn gds_cells<'a>(&self, roles: impl Iterator<Item = &'a str>) -> Vec<GdsCell> {
        let used: std::collections::BTreeSet<&str> = roles.collect();
        used.iter()
            .map(|r| {
                let c = &self.cells[*r];
                GdsCell {
                    layout: Layout {
                        name: c.name.clone(),
                        rects: c.shapes.rects.clone(),
                        labels: Vec::new(),
                        width: c.cols * self.tech.pitch,
                        height: c.rows * self.tech.pitch,
                    },
                    refs: Vec::new(),
                }
            })
            .collect()
    }

    #[doc = "Write this library as `library.json`, `library.gds`, and `library.spice` in `dir`."]
    pub fn export(&self, dir: &Path) -> Result<(), String> {
        let entries: Vec<String> = self
            .cells
            .iter()
            .map(|(role, c)| format!("    {{\"kind\": \"{role}\", \"cell\": \"{}\"}}", c.name))
            .collect();
        let json = format!(
            "{{\n  \"schema_version\": \"{LIBRARY_SCHEMA}\",\n  \"name\": \"{}\",\n  \"pdk\": \"{LIBRARY_PDK}\",\n  \"gds\": \"library.gds\",\n  \"spice\": \"library.spice\",\n  \"cells\": [\n{}\n  ]\n}}\n",
            self.name,
            entries.join(",\n")
        );
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (file, bytes) in [
            ("library.json", json.as_bytes()),
            ("library.gds", &self.gds),
            ("library.spice", self.spice.as_bytes()),
        ] {
            let path = dir.join(file);
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }
}

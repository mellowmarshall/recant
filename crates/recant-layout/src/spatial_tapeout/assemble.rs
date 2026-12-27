use super::geometry::{Grid, Routing};
use super::{Bounds, Invalid, Mask, Point, Result, require};
use crate::full_die::ClockIsland;
use crate::full_die_3d::{FullDie3dSpec, Landing, assemble_full_die_3d};
use crate::island_floorplan::PlacedIsland;
use crate::shapes::{Label, Layout, Rect};
use crate::spatial_links::{
    LinkParasitics, RoutedSpatialLink, SpatialLinkType, spice::sanitize_ident,
};
use std::collections::BTreeMap;

#[doc = "Immutable, grid-checked stack shared by all three exchange formats."]
pub struct Tapeout {
    pub(super) name: String,
    pub(super) id: String,
    pub(super) grid: Grid,
    pub(super) cells: Vec<Cell>,
    pub(super) nets: Vec<Net>,
}

pub(super) struct Cell {
    pub layout: Layout,
    pub origin: Point,
    pub guard: (Mask, Bounds),
    pub clocks: Vec<Clock>,
}

pub(super) struct Clock {
    pub name: String,
    pub pin: String,
    pub root: Point,
    pub root_mask: Mask,
    pub metal: Vec<(Mask, Bounds)>,
}

pub(super) struct Net {
    pub name: String,
    pub kind: SpatialLinkType,
    pub source: String,
    pub target: String,
    pub start: Point,
    pub label: Mask,
    pub route: Routing,
    pub rc: LinkParasitics,
}

impl Tapeout {
    pub(super) fn clocks(&self) -> impl Iterator<Item = (&str, &Clock)> {
        self.cells.iter().flat_map(|cell| {
            cell.clocks
                .iter()
                .map(|clk| (cell.layout.name.as_str(), clk))
        })
    }

    pub(super) fn keepouts(&self) -> impl Iterator<Item = (Mask, Bounds)> {
        self.cells.iter().map(|c| c.guard).chain(
            self.nets
                .iter()
                .flat_map(|n| n.route.keepouts.iter().copied()),
        )
    }
}

fn cell(
    grid: &Grid,
    tier: u8,
    site: &PlacedIsland,
    clock: &ClockIsland,
    name: String,
) -> Result<Cell> {
    let r = site.core;
    let (origin, end) = grid.rect((r.x0 as f64, r.y0 as f64), (r.x1 as f64, r.y1 as f64))?;
    let width = i64::from(end.0 - origin.0);
    let height = i64::from(end.1 - origin.1);
    let mut layout = Layout {
        name,
        width,
        height,
        rects: vec![(
            grid.mask("ISLAND", tier).layer,
            Rect::new(0, 0, width, height),
        )],
        labels: Vec::new(),
    };
    let local = |p: Point| (i64::from(p.0 - origin.0), i64::from(p.1 - origin.1));
    let mut clocks = Vec::new();
    let (rows, cols) = site.spec.clock_grid;
    let root_mask = grid.mask(
        if cols >= rows && (rows > 1 || cols > 1) {
            "M5"
        } else {
            "M4"
        },
        tier,
    );
    for phase in &clock.phases {
        let mut metal = Vec::new();
        for shape in &phase.metal {
            let b = &shape.bounds;
            let (lo, hi) = grid.rect((b.x0, b.y0), (b.x1, b.y1))?;
            let mask = grid.mask(shape.layer, tier);
            metal.push((mask, (lo, hi)));
            let (x0, y0) = local(lo);
            let (x1, y1) = local(hi);
            require(
                x0 >= 0 && y0 >= 0 && x1 <= width && y1 <= height,
                "clock outside macro",
            )?;
            layout.rects.push((mask.layer, Rect::new(x0, y0, x1, y1)));
        }
        let root = grid.point(phase.nodes_um[0])?;
        for (i, node) in std::iter::once(&0).chain(&phase.taps).enumerate() {
            let (x, y) = local(grid.point(phase.nodes_um[*node])?);
            require(
                (0..=width).contains(&x) && (0..=height).contains(&y),
                "clock node outside macro",
            )?;
            let text = if i == 0 {
                phase.name.clone()
            } else {
                format!("{}_tap{i}", phase.name)
            };
            layout.labels.push(Label {
                layer: grid.mask("PIN", tier).layer,
                x,
                y,
                text,
            });
        }
        clocks.push(Clock {
            name: format!("CLK_{}_{}", layout.name, phase.name),
            pin: phase.name.clone(),
            root,
            root_mask,
            metal,
        });
    }
    let mut violations = Vec::new();
    crate::drc_checks::run_layout_drc(&layout, &grid.rules, &mut violations);
    require(violations.is_empty(), "island layout DRC failed")?;
    let g = site.keepout();
    let guard = (
        grid.mask("KEEP", tier),
        grid.rect((g.x0 as f64, g.y0 as f64), (g.x1 as f64, g.y1 as f64))?,
    );
    Ok(Cell {
        layout,
        origin,
        guard,
        clocks,
    })
}

#[doc = "Place both tiers, route the requested channels and run full-stack and spatial Co-DRC."]
pub fn assemble(spec: &FullDie3dSpec) -> Result<Tapeout> {
    build(spec, None)
}

#[doc = "Import an existing routing only if it matches the checked stack and fresh extraction exactly."]
pub fn assemble_routed(spec: &FullDie3dSpec, links: &[RoutedSpatialLink]) -> Result<Tapeout> {
    build(spec, Some(links))
}

fn build(spec: &FullDie3dSpec, supplied: Option<&[RoutedSpatialLink]>) -> Result<Tapeout> {
    let grid = Grid::new(&spec.rules)?;
    let die = assemble_full_die_3d(spec)?;
    let spatial = die.spatial();
    let links = supplied.unwrap_or(spatial.links());
    require(links.len() == spec.links.len(), "unrouted spatial channel")?;
    if supplied.is_some() {
        let mut imported = spatial.clone();
        imported.links = links.to_vec();
        crate::spatial_links::check_spatial_co_drc(&imported)?;
        require(
            links == spatial.links(),
            "routes differ from the checked clock and island placement",
        )?;
    }
    let mut cells = Vec::new();
    let mut instances = BTreeMap::new();
    for (tier, plane) in die.tiers().iter().enumerate() {
        let tier = tier as u8;
        for (site, clock) in plane.floorplan().islands.iter().zip(plane.clocks()) {
            let name = format!(
                "T{tier}_{}_{}",
                cells.len(),
                sanitize_ident(&site.spec.name)
            );
            require(name.len() <= 32, "GDS cell name too long")?;
            instances.insert((tier, site.spec.name.clone()), name.clone());
            cells.push(cell(&grid, tier, site, clock, name)?);
        }
    }
    let instance = |l: &Landing| {
        instances
            .get(&(l.tier, l.island.clone()))
            .cloned()
            .ok_or_else(|| Invalid("missing island macro".into()))
    };
    let id = if die.name().len() <= 32
        && die
            .name()
            .bytes()
            .all(|c| c == b'_' || c.is_ascii_alphanumeric())
    {
        die.name().to_owned()
    } else {
        sanitize_ident(die.name())
    };
    require(
        cells.iter().all(|c| c.layout.name != id),
        "duplicate top cell",
    )?;
    let mut nets = Vec::new();
    for (channel, link) in spec.links.iter().zip(links) {
        let name = &link.spec.name;
        require(
            name.len() <= 128
                && name.as_bytes()[0].is_ascii_alphabetic()
                && name.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
                && !name.starts_with("CLK_"),
            "invalid DEF net identifier",
        )?;
        let src = link.spec.src;
        let route = grid.routing(link, spatial.rules())?;
        let label = route
            .traces
            .first()
            .map(|t| t.mask)
            .or_else(|| {
                route
                    .cuts
                    .iter()
                    .find(|(mask, _)| mask.layer.1 == u16::from(src.tier))
                    .map(|(mask, _)| *mask)
            })
            .ok_or_else(|| Invalid(format!("unrouted channel {name}")))?;
        nets.push(Net {
            name: name.clone(),
            kind: link.spec.kind,
            source: instance(&channel.src)?,
            target: instance(&channel.dst)?,
            start: grid.point((src.x_um, src.y_um))?,
            route,
            label,
            rc: link.parasitics.clone(),
        });
    }
    Ok(Tapeout {
        name: die.name().to_owned(),
        id,
        grid,
        cells,
        nets,
    })
}

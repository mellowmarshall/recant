use super::declarations::{target, width};
use super::{
    Declarations, LoweredSpatialProgram, RingLayout, SpatialAstError as Error, StateSlot, Transfer,
    ops,
};
use crate::spatial::{
    ChannelId, ChannelSpec, RegionId, RegionProgram, RegionSpec, SpatialProgram, wf,
};
use recant_ast::{ast::Program, check};
use std::collections::BTreeMap;

/// Lower a parsed core Program with its edition, array layout and spatial metadata.
/// Use [`spatial_declarations!`](crate::spatial_declarations) with the
/// checked contract and spatial views of the same module.
/// The core checker and Law L13 validator run before a result is returned.
///
/// `[I] UNCALIBRATED` domain clocks in ps are PISA (default) and native 1000,
/// 2LAL 200, S2LAL 300, RTWO 100 and optical 40. All three adiabatic domains
/// use Adiabatic2Lal, including the eight-tap S2LAL approximation of RTWO.
/// The remaining targets use PisaT, NativeHost and OpticalMzi respectively.
pub fn lower_program(
    ast: &Program,
    declarations: &Declarations<'_>,
) -> Result<LoweredSpatialProgram, Error> {
    if declarations.edition != "2028" {
        return Err(Error::EditionRequired);
    }
    if declarations.regions.is_empty() || declarations.channels.is_empty() {
        return Err(Error::MissingDeclarations);
    }
    check::check(ast).map_err(Error::InvalidAst)?;
    let widths = declarations
        .channels
        .iter()
        .map(|c| width(c.element))
        .collect::<Result<Vec<_>, _>>()?;
    let mut program = SpatialProgram::default();
    let mut region_names = BTreeMap::new();
    let mut channel_names = BTreeMap::new();
    let mut state_layout = BTreeMap::new();
    let mut channel_layout = BTreeMap::new();
    let mut vars = ast.vars.iter().enumerate();
    let mut register = |expected: String| {
        vars.next()
            .filter(|(_, v)| v.text == expected)
            .map(|(index, _)| index)
            .ok_or(Error::Layout(expected))
    };
    for (index, r) in declarations.regions.iter().enumerate() {
        let id = RegionId(index.try_into().map_err(|_| Error::ExpansionLimit)?);
        if region_names.insert(r.name.to_owned(), id).is_some() {
            return Err(Error::Duplicate(r.name.into()));
        }
        let (arch, clock_period_ps) = target(r.arch)?;
        program.topology.regions.push(RegionSpec {
            id,
            name: r.name.into(),
            arch,
            clock_period_ps,
            local_words: r.state.len(),
        });
        program.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: Vec::new(),
        });
        for (reg, name) in r.state.iter().enumerate() {
            let flat = register(format!("{}::{name}", r.name))?;
            state_layout.insert(
                (r.name.into(), name.clone()),
                StateSlot {
                    region: id,
                    reg,
                    flat,
                },
            );
        }
    }
    let endpoint = |name: &str| {
        region_names
            .get(name)
            .copied()
            .ok_or_else(|| Error::UnknownRegion(name.into()))
    };
    let mut arrays = declarations.arrays.iter();
    let mut flat_words = ast.vars.len();
    let mut memory = |name: String| {
        let array = arrays
            .next()
            .filter(|a| a.name == name && a.len > 0)
            .ok_or_else(|| Error::Layout(name.clone()))?;
        let start = flat_words;
        if start - ast.vars.len() != array.base as usize {
            return Err(Error::Layout(name));
        }
        flat_words = start
            .checked_add(array.len as usize)
            .ok_or(Error::ExpansionLimit)?;
        Ok(start..flat_words)
    };
    let mut sites = BTreeMap::new();
    for (index, c) in declarations.channels.iter().enumerate() {
        let id = ChannelId(index.try_into().map_err(|_| Error::ExpansionLimit)?);
        if region_names.contains_key(c.name) || channel_names.insert(c.name.into(), id).is_some() {
            return Err(Error::Duplicate(c.name.into()));
        }
        let capacity = usize::try_from(c.capacity)
            .ok()
            .filter(|&n| n != 0)
            .ok_or_else(|| Error::InvalidCapacity(c.name.into()))?;
        program.topology.channels.push(ChannelSpec {
            id,
            name: c.name.into(),
            src: endpoint(c.src)?,
            dst: endpoint(c.dst)?,
            word_bits: widths[index],
            capacity,
            link: c.link,
        });
        for site in &c.sites {
            if sites.insert(site.span, (id, site)).is_some() {
                return Err(Error::Layout(c.name.into()));
            }
        }
        let field = |suffix| format!("$stream${}${suffix}", c.name);
        let buffer = memory(field("buf"))?;
        if buffer.len() != capacity {
            return Err(Error::Layout(c.name.into()));
        }
        let head = register(field("head"))?;
        let tail = register(field("tail"))?;
        let count = register(field("count"))?;
        let receipts = if c.sites.iter().any(|s| s.transfer == Transfer::Commit) {
            Some((register(field("written"))?, memory(field("receipts"))?))
        } else {
            None
        };
        channel_layout.insert(
            id,
            RingLayout {
                head,
                tail,
                count,
                buffer,
                receipts,
                peak: 0,
                words: 0,
            },
        );
    }
    if arrays.next().is_some()
        || declarations.declared > ast.vars.len()
        || vars.len() != ast.vars.len() - declarations.declared
    {
        return Err(Error::Layout("unexpected state or memory".into()));
    }
    let mut lowered = LoweredSpatialProgram {
        program,
        region_names,
        channel_names,
        state_layout,
        channel_layout,
        flat_words,
        call_order: vec![],
        commit_order: vec![],
        temporaries: declarations.declared..ast.vars.len(),
    };
    ops::traces(&mut lowered, ast, declarations, sites)?;
    let mut commits = vec![0usize; declarations.channels.len()];
    for &id in &lowered.commit_order {
        commits[id.0 as usize] += 1;
    }
    for (&id, ring) in &lowered.channel_layout {
        let index = id.0 as usize;
        if let Some((_, receipts)) = &ring.receipts
            && receipts.len() < commits[index]
        {
            return Err(Error::Layout(declarations.channels[index].name.into()));
        }
    }
    wf::check(&lowered.program)?;
    Ok(lowered)
}

#![doc = "Read spatial declarations before elaborating their state."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::spatial::{Architecture as Arch, Channel, Link, Region, SpatialGraph};
use crate::structs::{self, StructLayout};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

pub(crate) fn constants(tree: &Cst, reader: &Reader<'_>) -> Result<StructLayout, Diagnostic> {
    let decls = header_kids(tree, Declaration)
        .into_iter()
        .filter(|d| matches!(d.kids[0].rule, ConstDeclaration | ConstFunction))
        .map(|d| reader.top_decl(d))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(structs::build_decls(
        &decls,
        &HashSet::new(),
        StructLayout::default(),
        &mut Vec::new(),
    )
    .2)
}

pub(crate) fn declarations(
    tree: &Cst,
    r: &Reader<'_>,
    layout: &StructLayout,
) -> Result<SpatialGraph, Diagnostic> {
    let mut graph = SpatialGraph::default();
    let mut names = HashSet::new();
    for node in kids(tree, RegionDefinition) {
        let name = r.name(kids(node, Identifier)[0])?;
        if !names.insert(name.text.clone()) {
            return Err(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("duplicate region `{}`", name.text),
            ));
        }
        let arch = match kids(node, Architecture).first() {
            None => Arch::default(),
            Some(a) => match r.toks[a.start].text.as_str() {
                "pisa" => Arch::Pisa,
                "2lal" => Arch::TwoLal,
                "s2lal" => Arch::S2Lal,
                "rtwo" => Arch::Rtwo,
                "optical" => Arch::Optical,
                "native" => Arch::Native,
                other => {
                    return Err(Diagnostic::new(
                        Code::InvalidChannelSpec,
                        r.span(a),
                        format!("unknown region architecture `{other}`"),
                    ));
                }
            },
        };
        let mut region = Region {
            name: name.text,
            arch,
            state: vec![],
            procedures: vec![],
            span: r.span(node),
        };
        for child in &node.kids {
            match child.rule {
                Declaration => {
                    let decl = &child.kids[0];
                    region.state.push(r.name(state_id(decl))?.text);
                }
                Procedure => region
                    .procedures
                    .push(r.name(kids(child, Identifier)[0])?.text),
                _ => {}
            }
        }
        graph.regions.push(region);
    }
    for node in kids(tree, ChannelDeclaration) {
        let ids = kids(node, Identifier);
        let name = r.name(ids[0])?;
        let src = r.name(ids[1])?;
        let dst = r.name(ids[2])?;
        for endpoint in [&src, &dst] {
            if !graph
                .regions
                .iter()
                .any(|region| region.name == endpoint.text)
            {
                return Err(Diagnostic::new(
                    Code::UnknownRegion,
                    endpoint.span,
                    format!("unknown region `{}`", endpoint.text),
                ));
            }
        }
        if !names.insert(name.text.clone()) {
            return Err(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("duplicate spatial name `{}`", name.text),
            ));
        }
        if src.text == dst.text {
            return Err(Diagnostic::new(
                Code::InvalidChannelSpec,
                dst.span,
                "the two channel endpoints must be distinct regions",
            ));
        }
        let link = match ids.get(3) {
            None => Link::default(),
            Some(id) => match r.toks[id.start].text.as_str() {
                "wire" => Link::Wire,
                "hybrid_bond" => Link::HybridBond,
                "serdes" => Link::Serdes,
                "wdm" => Link::Wdm,
                other => {
                    return Err(Diagnostic::new(
                        Code::InvalidChannelSpec,
                        r.span(id),
                        format!("unknown channel link `{other}`"),
                    ));
                }
            },
        };
        let element = r.scalar_type(node)?.ok_or_else(|| r.odd(node))?;
        let size = kids(node, ConstWord)[0];
        let capacity = constant(r, size, layout)
            .filter(|&n| n > 0 && n.checked_mul(element.words()).is_some())
            .ok_or_else(|| {
                Diagnostic::new(
                    Code::InvalidChannelSpec,
                    r.span(size),
                    "channel capacity must be a positive constant fitting in 32-bit address space",
                )
            })?;
        graph.channels.push(Channel {
            name: name.text,
            element,
            capacity,
            src: src.text,
            dst: dst.text,
            link,
            sites: vec![],
            span: r.span(node),
        });
    }
    Ok(graph)
}

pub(crate) fn state_id(decl: &Cst) -> &Cst {
    let ids = kids(decl, Identifier);
    ids[usize::from(matches!(decl.rule, StructDeclaration | EnumDeclaration))]
}

pub(crate) fn constant(r: &Reader<'_>, node: &Cst, layout: &StructLayout) -> Option<u32> {
    let expr = r.const_expr(node).ok()?;
    let exact = crate::for_loops::literal_integer(&expr, layout)?;
    u32::try_from(exact).ok().filter(|&n| {
        crate::const_word::evaluate(&expr, r.span(node), layout, &mut vec![]) == Some(n)
    })
}

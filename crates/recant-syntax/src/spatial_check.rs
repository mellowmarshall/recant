#![doc = "Resolve region scopes and assign each channel endpoint to one procedure."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::scoped_map::ScopedMap;
use crate::spatial::{Channel, Operation, Region, Site, SpatialGraph};
use crate::spatial_parse::state_id;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

pub(crate) fn resolve(
    tree: &mut Cst,
    tokens: &mut [Token],
    graph: &mut SpatialGraph,
) -> Result<(), Diagnostic> {
    let mut items = Vec::new();
    let mut state = Vec::new();
    let mut regions = graph.regions.iter();
    let module_values = header_kids(tree, Declaration)
        .into_iter()
        .filter_map(|d| d.kids.first())
        .filter(|d| {
            matches!(
                d.rule,
                ConstDeclaration
                    | VariableDeclaration
                    | ArrayDeclaration
                    | StructDeclaration
                    | EnumDeclaration
            )
        })
        .map(|d| tokens[state_id(d).start].text.clone())
        .collect();
    let globals = kids(tree, Procedure)
        .into_iter()
        .map(|p| tokens[kids(p, Identifier)[0].start].text.clone())
        .collect();
    let mut scope = Scope {
        tokens,
        regions: &graph.regions,
        channels: &mut graph.channels,
        globals,
        module_values,
    };
    for item in std::mem::take(&mut tree.kids) {
        match item.rule {
            RegionDefinition => {
                let owner = regions.next().expect("one entry per region");
                for child in item.kids {
                    match child.rule {
                        Declaration => {
                            let id = state_id(&child.kids[0]);
                            let text = &mut scope.tokens[id.start].text;
                            *text = format!("{}::{text}", owner.name);
                            state.push(child);
                        }
                        Procedure => {
                            scope.procedure(&child, Some(owner), None)?;
                            items.push(child);
                        }
                        _ => {}
                    }
                }
            }
            ChannelDeclaration => {}
            _ => {
                scope.procedure(&item, None, None)?;
                items.push(item);
            }
        }
    }
    if let Some(header) = items.iter_mut().find(|n| n.rule == ModuleHeader) {
        header.kids.extend(state);
    }
    tree.kids = items;
    Ok(())
}

struct Scope<'a> {
    tokens: &'a mut [Token],
    regions: &'a [Region],
    channels: &'a mut [Channel],
    globals: HashSet<String>,
    module_values: HashSet<String>,
}

struct Context<'a> {
    owner: Option<&'a Region>,
    procedure: String,
    horizon: bool,
    bindings: ScopedMap<()>,
}

impl Scope<'_> {
    fn procedure(
        &mut self,
        node: &Cst,
        owner: Option<&Region>,
        implementation: Option<(&str, &[Name])>,
    ) -> Result<(), Diagnostic> {
        if node.rule == ImplBlock {
            let params = crate::const_generics_check::parameters(node, self.tokens)?;
            let ty: String = node
                .kids
                .iter()
                .filter(|item| {
                    matches!(
                        item.rule,
                        ImplTraitHeader | Identifier | ModernType | TypeConstArguments
                    )
                })
                .flat_map(|item| &self.tokens[item.start..item.end])
                .map(|token| match token.text.as_str() {
                    "for" => " for ",
                    text => text,
                })
                .collect();
            for method in kids(node, Procedure) {
                let region = method_endpoint(method, self.tokens, self.channels)
                    .and_then(|name| self.regions.iter().find(|region| region.name == name));
                self.procedure(method, region, Some((&ty, &params)))?;
            }
            return Ok(());
        }
        if !matches!(
            node.rule,
            Procedure | LawDefinition | ProofDefinition | TraitMethodItem
        ) {
            for child in &node.kids {
                self.procedure(child, owner, implementation)?;
            }
            return Ok(());
        }
        let r = Reader::new(self.tokens);
        let id = kids(node, Identifier)[0];
        let procedure = r.name(id)?.text;
        let horizon = kids(node, EffectClause)
            .into_iter()
            .flat_map(|e| kids(e, NeedsClause))
            .flat_map(|n| kids(n, EffectList))
            .flat_map(|list| kids(list, Identifier))
            .any(|i| self.tokens[i.start].text == "Horizon");
        let mut bindings = ScopedMap::new();
        for param in crate::const_generics_check::parameters(node, self.tokens)? {
            bindings.insert(param.text, ());
        }
        for decl in kids(node, ParameterList)
            .into_iter()
            .flat_map(|p| kids(p, Parameter))
            .flat_map(|p| kids(p, ParameterDeclaration))
            .filter_map(|d| d.kids.first())
        {
            bindings.insert(r.name(state_id(decl))?.text, ());
        }
        let procedure = if let Some((ty, params)) = implementation {
            for param in params {
                bindings.insert(param.text.clone(), ());
            }
            bindings.insert("self".into(), ());
            format!("{ty}::{procedure}")
        } else {
            if let Some(region) = owner
                && procedure != "main"
            {
                self.tokens[id.start].text = format!("{}::{procedure}", region.name);
            }
            procedure
        };
        let mut context = Context {
            owner,
            procedure,
            horizon,
            bindings,
        };
        self.walk(node, &mut context)
    }

    fn walk(&mut self, node: &Cst, context: &mut Context<'_>) -> Result<(), Diagnostic> {
        let r = Reader::new(self.tokens);
        match node.rule {
            ChannelStatement => {
                let id = r.name(kids(node, Identifier)[0])?;
                let operation = match self.tokens[node.start].text.as_str() {
                    "send" => Operation::Send,
                    "recv" => Operation::Recv,
                    _ => Operation::Commit,
                };
                let Some(channel) = self.channels.iter_mut().find(|ch| ch.name == id.text) else {
                    return Err(Diagnostic::new(
                        Code::ChannelOwnershipViolation,
                        id.span,
                        format!("unknown channel `{}`", id.text),
                    ));
                };
                let span = r.span(node);
                let place = node
                    .kids
                    .iter()
                    .find(|k| matches!(k.rule, Place | ArrayElement))
                    .map(|p| {
                        self.tokens[p.start..p.end]
                            .iter()
                            .map(|t| t.text.as_str())
                            .collect()
                    });
                endpoint(
                    channel,
                    context,
                    Site {
                        procedure: context.procedure.clone(),
                        operation,
                        place,
                        span,
                    },
                )?;
            }
            MethodTarget if !kids(node, Place).is_empty() => {}
            Place | VariantTag | MethodTarget => {
                let mut ids = kids(node, Identifier);
                if node.rule == MethodTarget {
                    ids.pop();
                }
                let name = r.name(ids[0])?;
                if context.bindings.get(&name.text).is_some() {
                    return Ok(());
                }
                if let Some(id) = ids.get(1)
                    && let Some(region) = self.regions.iter().find(|reg| reg.name == name.text)
                    && context.owner != Some(region)
                    && region.state.contains(&r.name(id)?.text)
                {
                    return Err(Diagnostic::new(
                        Code::CrossRegionAccess,
                        r.span(node),
                        format!("state belongs to region `{}`", region.name),
                    ));
                }
                if node.rule == VariantTag {
                    return Ok(());
                }
                let (prefix, bare) = name
                    .text
                    .split_once("::")
                    .map_or((None, name.text.as_str()), |(p, b)| (Some(p), b));
                if let Some(owner) = context.owner
                    && prefix.is_none()
                    && owner.state.iter().any(|s| s == bare)
                {
                    self.tokens[node.start].text = format!("{}::{bare}", owner.name);
                } else if (prefix.is_some() || !self.module_values.contains(bare))
                    && let Some(other) = self.regions.iter().find(|reg| {
                        prefix.is_none_or(|p| p == reg.name) && reg.state.iter().any(|s| s == bare)
                    })
                    && context.owner != Some(other)
                {
                    return Err(Diagnostic::new(
                        Code::CrossRegionAccess,
                        name.span,
                        format!("state `{bare}` belongs to region `{}`", other.name),
                    ));
                } else if self.channels.iter().any(|ch| ch.name == name.text) {
                    return Err(Diagnostic::new(
                        Code::ChannelOwnershipViolation,
                        name.span,
                        "a channel cannot be used as a place or passed by reference",
                    ));
                }
            }
            CallStatement | UncallStatement => {
                if let Some(id) = kids(node, Identifier).first() {
                    let name = r.name(id)?;
                    let mut choices = self
                        .regions
                        .iter()
                        .filter(|reg| reg.procedures.contains(&name.text));
                    let owner = context
                        .owner
                        .filter(|reg| reg.procedures.contains(&name.text));
                    if let Some(region) = owner.or_else(|| {
                        if self.globals.contains(&name.text) {
                            return None;
                        }
                        let first = choices.next()?;
                        choices.next().is_none().then_some(first)
                    }) {
                        self.tokens[id.start].text = format!("{}::{}", region.name, name.text);
                    }
                    let resolved = Reader::new(self.tokens).name(id)?;
                    if let Some((prefix, _)) = resolved.text.split_once("::")
                        && self.regions.iter().any(|reg| reg.name == prefix)
                        && context.owner.is_some_and(|reg| reg.name != prefix)
                    {
                        return Err(Diagnostic::new(
                            Code::CrossRegionAccess,
                            name.span,
                            "a region cannot call another region",
                        ));
                    }
                }
            }
            _ => {}
        }
        if matches!(node.rule, Statements | WithStatement) {
            let mark = context.bindings.mark();
            if node.rule == WithStatement {
                for block in kids(node, Statements) {
                    self.statements(block, context)?;
                }
            } else {
                self.statements(node, context)?;
            }
            context.bindings.rollback(mark);
            return Ok(());
        }
        let mut first_body = true;
        for child in &node.kids {
            let mark = context.bindings.mark();
            if child.rule == Statements && matches!(node.rule, LocalStatement | ForStatement) {
                self.bind(node, context);
            }
            if matches!(node.rule, MatchArm | ModernIfLet)
                && (child.rule == MatchGuard || child.rule == Statements && first_body)
            {
                for pattern in kids(node, MatchPattern) {
                    self.bind_pattern(pattern, context);
                }
            }
            self.walk(child, context)?;
            context.bindings.rollback(mark);
            first_body &= child.rule != Statements;
        }
        Ok(())
    }

    fn statements(&mut self, block: &Cst, context: &mut Context<'_>) -> Result<(), Diagnostic> {
        for statement in &block.kids {
            self.walk(statement, context)?;
            if let Some(binding) = statement.kids.first().filter(|n| n.rule == LetStatement) {
                self.bind(binding, context);
            }
        }
        Ok(())
    }

    fn bind(&self, node: &Cst, context: &mut Context<'_>) {
        if let Some(id) = kids(node, Identifier).first() {
            context
                .bindings
                .insert(self.tokens[id.start].text.clone(), ());
        }
    }

    fn bind_pattern(&self, node: &Cst, context: &mut Context<'_>) {
        for child in &node.kids {
            match child.rule {
                ModernPatternAlternative => self.bind_pattern(child, context),
                TuplePattern | RecordPattern | ModernRecordPattern => {
                    for id in kids(child, Identifier) {
                        let name = &self.tokens[id.start].text;
                        if name != "_" {
                            context.bindings.insert(name.clone(), ());
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn method_endpoint<'a>(
    node: &Cst,
    tokens: &[Token],
    channels: &'a [Channel],
) -> Option<&'a str> {
    if node.rule == ChannelStatement {
        let name = &tokens[kids(node, Identifier)[0].start].text;
        let channel = channels.iter().find(|c| c.name == *name)?;
        return Some(if tokens[node.start].text == "send" {
            &channel.src
        } else {
            &channel.dst
        });
    }
    node.kids
        .iter()
        .find_map(|c| method_endpoint(c, tokens, channels))
}

fn endpoint(channel: &mut Channel, ctx: &Context<'_>, site: Site) -> Result<(), Diagnostic> {
    let send = site.operation == Operation::Send;
    let expected = if send { &channel.src } else { &channel.dst };
    if ctx.owner.is_none_or(|region| region.name != *expected) {
        return Err(Diagnostic::new(
            Code::ChannelEndpointAliasing,
            site.span,
            format!(
                "this endpoint of `{}` belongs to region `{expected}`",
                channel.name
            ),
        ));
    }
    if let Some(previous) = channel
        .sites
        .iter()
        .find(|s| (s.operation == Operation::Send) == send)
        && previous.procedure != site.procedure
    {
        return Err(endpoint_alias(
            site.span,
            &previous.procedure,
            &channel.name,
        ));
    }
    if site.operation == Operation::Commit && !ctx.horizon {
        return Err(Diagnostic::new(
            Code::ChannelHorizonRequired,
            site.span,
            format!("commit in `{}` requires needs(Horizon)", site.procedure),
        ));
    }
    channel.sites.push(site);
    Ok(())
}

pub(crate) fn endpoint_alias(span: Span, procedure: &str, channel: &str) -> Diagnostic {
    Diagnostic::new(
        Code::ChannelEndpointAliasing,
        span,
        format!("procedure `{procedure}` already owns this endpoint of `{channel}`"),
    )
}

pub(crate) fn ownership(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::ChannelOwnershipViolation, span, message)
}

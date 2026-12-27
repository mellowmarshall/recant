#![doc = "LSP symbol indexing, name resolution, outline details, and semantic tokens for Edition 2028 spatial items."]

use crate::analysis::{Analysis, Resolved};
use crate::imports::Source;
use crate::spatial_model::SpatialModel;
use crate::symbols::{Class, Index, Symbol};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

impl Index<'_> {
    pub(crate) fn region_definition(&mut self, node: &Cst) {
        let Some(name_node) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, Class::Region, name_node) else {
            return;
        };
        let mut end = node.end;
        while end > node.start && self.tokens[end - 1].text == ";" {
            end -= 1;
        }
        if let Some(last) = self.tokens.get(end.saturating_sub(1)) {
            symbol.span.end = last.span.end;
        }
        let sig_end = node
            .kids
            .iter()
            .find(|n| n.rule == Rule::Architecture)
            .and_then(|a| self.span(a))
            .map_or(symbol.selection.end, |s| s.end);
        symbol.signature = Span::new(self.tokens[node.start].span.start, sig_end);
        let region_name = symbol.name.clone();
        let region_span = symbol.span;
        self.symbols.push(symbol);
        for child in &node.kids {
            match child.rule {
                Rule::Declaration => {
                    if let Some(decl) = child.kids.first() {
                        self.declaration(decl, Some(region_span), None);
                    }
                }
                Rule::Procedure => {
                    let start = self.symbols.len();
                    self.procedure(child);
                    if let Some(proc_symbol) = self.symbols[start..]
                        .iter_mut()
                        .find(|s| s.class == Class::Procedure)
                    {
                        proc_symbol.owner = Some(region_name.clone());
                        proc_symbol.scope = Some(region_span);
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn channel_declaration(&mut self, node: &Cst) {
        let Some(name_node) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(mut symbol) = self.symbol(node, Class::Channel, name_node) else {
            return;
        };
        let mut end = node.end;
        while end > node.start && self.tokens[end - 1].text == ";" {
            end -= 1;
        }
        if let Some(last) = self.tokens.get(end.saturating_sub(1)) {
            symbol.span.end = last.span.end;
            symbol.signature = symbol.span;
        }
        if let Some(scalar) = node.kids.iter().find(|n| n.rule == Rule::ScalarType)
            && let Some(tok) = self.token(scalar)
        {
            symbol.scalar = Some(tok.text.clone());
        }
        self.symbols.push(symbol);
    }

    pub(crate) fn recover_spatial(&mut self, source: &Source) {
        if !recant_syntax::edition::is_spatial(self.tokens) {
            return;
        }
        let model = SpatialModel::build(source);
        for region in &model.regions {
            let exists = self
                .symbols
                .iter()
                .any(|s| s.class == Class::Region && s.selection == region.selection);
            if !exists {
                self.symbols.push(Symbol {
                    name: region.name.clone(),
                    class: Class::Region,
                    span: region.span,
                    selection: region.selection,
                    signature: region.signature,
                    scope: None,
                    owner: None,
                    scalar: None,
                    struct_type: None,
                    initializer: None,
                    secret: false,
                });
            }
            for state in &region.state {
                let state_exists = self
                    .symbols
                    .iter()
                    .any(|s| s.selection == state.selection && s.scope == Some(region.span));
                if !state_exists {
                    let is_array = state.ty.starts_with('[');
                    self.symbols.push(Symbol {
                        name: state.name.clone(),
                        class: if is_array {
                            Class::Array
                        } else {
                            Class::Variable
                        },
                        span: state.span,
                        selection: state.selection,
                        signature: state.span,
                        scope: Some(region.span),
                        owner: None,
                        scalar: crate::symbols::scalar(&state.ty).then(|| state.ty.clone()),
                        struct_type: None,
                        initializer: None,
                        secret: state.secret,
                    });
                }
            }
            for symbol in &mut self.symbols {
                if symbol.class == Class::Procedure
                    && symbol.owner.is_none()
                    && symbol.scope.is_none()
                    && symbol.selection.start >= region.span.start
                    && symbol.selection.end <= region.span.end
                {
                    symbol.owner = Some(region.name.clone());
                    symbol.scope = Some(region.span);
                }
            }
            for proc in &region.procedures {
                let proc_exists = self
                    .symbols
                    .iter()
                    .any(|s| s.class == Class::Procedure && s.selection == proc.selection);
                if !proc_exists {
                    self.symbols.push(Symbol {
                        name: proc.name.clone(),
                        class: Class::Procedure,
                        span: proc.span,
                        selection: proc.selection,
                        signature: proc.selection,
                        scope: Some(region.span),
                        owner: Some(region.name.clone()),
                        scalar: None,
                        struct_type: None,
                        initializer: None,
                        secret: false,
                    });
                }
            }
        }
        for channel in &model.channels {
            let exists = self
                .symbols
                .iter()
                .any(|s| s.class == Class::Channel && s.selection == channel.selection);
            if !exists {
                self.symbols.push(Symbol {
                    name: channel.name.clone(),
                    class: Class::Channel,
                    span: channel.span,
                    selection: channel.selection,
                    signature: channel.span,
                    scope: None,
                    owner: None,
                    scalar: channel.elem_type.clone(),
                    struct_type: None,
                    initializer: None,
                    secret: false,
                });
            }
        }
    }
}

pub(crate) fn resolve_spatial<'a>(
    doc: &'a Analysis,
    file: usize,
    index: usize,
) -> Option<Option<Resolved<'a>>> {
    let tokens = &doc.graph.files[file].tokens;
    if !recant_syntax::edition::is_spatial(tokens) {
        return None;
    }
    let token = tokens.get(index)?;
    if file == 0
        && (doc.spatial.is_region_at(token.span)
            || doc.spatial.region_arch_at(token.span).is_some()
            || doc.spatial.channel_link_at(token.span).is_some())
    {
        return Some(None);
    }
    if file == 0 && doc.spatial.is_channel_endpoint(token.span) {
        return Some(doc.named(file, token.span.start, &token.text, Some(Class::Region)));
    }
    if file == 0 && doc.spatial.is_channel_op_target(token.span) {
        return Some(doc.named(file, token.span.start, &token.text, Some(Class::Channel)));
    }
    let prev = index
        .checked_sub(1)
        .and_then(|p| tokens.get(p))
        .map(|t| t.text.as_str());
    let next = tokens.get(index + 1).map(|t| t.text.as_str());
    if matches!(prev, Some("cant" | "recant" | "call" | "uncall"))
        && !(next == Some("::") && tokens.get(index + 2).is_some_and(|t| t.text != "<"))
        && !matches!(next, Some("." | "["))
        && let Some(hit) = resolve_region_procedure(doc, file, token.span.start, &token.text)
    {
        return Some(Some(hit));
    }
    None
}

fn resolve_region_procedure<'a>(
    doc: &'a Analysis,
    file: usize,
    offset: usize,
    name: &str,
) -> Option<Resolved<'a>> {
    let symbols = &doc.indexes[file];
    let mut matches = doc
        .index
        .by_name(file, name)
        .iter()
        .map(|&idx| &symbols[idx])
        .filter(|s| {
            s.class == Class::Procedure
                && s.owner.as_deref().is_some_and(|owner| {
                    doc.index.by_name(file, owner).iter().any(|&ridx| {
                        symbols[ridx].class == Class::Region && s.scope == Some(symbols[ridx].span)
                    })
                })
        });
    let symbol = matches
        .clone()
        .find(|s| {
            s.scope
                .is_some_and(|scope| crate::symbols::contains(scope, offset))
        })
        .or_else(|| {
            if doc
                .named_matching(file, offset, name, Symbol::callable)
                .is_some()
            {
                return None;
            }
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        })?;
    Some(Resolved {
        file,
        symbol,
        secret: symbol.secret,
    })
}

pub(crate) fn member_call(rest: &[Token]) -> bool {
    matches!(rest, [open, ..] if matches!(open.text.as_str(), "(" | "<"))
        || matches!(rest, [sep, open, ..] if sep.text == "::" && open.text == "<")
}

pub(crate) fn region_member<'a>(
    doc: &'a Analysis,
    file: usize,
    region: &Symbol,
    member: &str,
    rest: &[Token],
) -> Option<Resolved<'a>> {
    let symbols = &doc.indexes[file];
    let symbol = doc
        .index
        .by_name(file, member)
        .iter()
        .map(|&idx| &symbols[idx])
        .find(|s| {
            s.scope == Some(region.span)
                && (matches!(s.class, Class::Variable | Class::Array)
                    || (s.class == Class::Procedure
                        && s.owner.as_deref() == Some(region.name.as_str())
                        && member_call(rest)))
        })?;
    Some(Resolved {
        file,
        symbol,
        secret: symbol.secret,
    })
}

pub(crate) fn region_members<'a>(doc: &'a Analysis, file: usize, base: usize) -> Vec<Resolved<'a>> {
    let tokens = &doc.graph.files[file].tokens;
    if !recant_syntax::edition::is_spatial(tokens) {
        return Vec::new();
    }
    let Some(token) = tokens.get(base) else {
        return Vec::new();
    };
    let Some(region) = doc.named(file, token.span.start, &token.text, Some(Class::Region)) else {
        return Vec::new();
    };
    let symbols = &doc.indexes[region.file];
    doc.index
        .by_owner(region.file, &region.symbol.name)
        .iter()
        .map(|&idx| &symbols[idx])
        .filter(|s| s.class == Class::Procedure && s.scope == Some(region.symbol.span))
        .map(|symbol| Resolved {
            file: region.file,
            symbol,
            secret: symbol.secret,
        })
        .collect()
}

pub(crate) fn outline_scoped(parent: Class, child: Class) -> bool {
    child == Class::Const
        || (matches!(parent, Class::Impl | Class::Trait)
            && matches!(child, Class::Procedure | Class::ConstFunction))
        || (parent == Class::Region
            && matches!(child, Class::Variable | Class::Array | Class::Procedure))
}

pub(crate) fn outline_detail(doc: &Analysis, symbol: &Symbol) -> Option<String> {
    match symbol.class {
        Class::Region => doc
            .spatial
            .regions
            .iter()
            .find(|r| r.selection == symbol.selection)
            .map(|r| format!("at {}", r.effective_arch())),
        Class::Channel => doc
            .spatial
            .channels
            .iter()
            .find(|c| c.selection == symbol.selection)
            .map(crate::spatial_model::ChannelInfo::detail),
        _ => None,
    }
}

pub(crate) fn semantic_token(doc: &Analysis, index: usize) -> Option<(usize, usize)> {
    let source = &doc.graph.files[0];
    if !recant_syntax::edition::is_spatial(&source.tokens) {
        return None;
    }
    let token = source.tokens.get(index)?;
    if token.text == "Stream" && token.kind == Kind::Terminal {
        return Some((1, 0));
    }
    if doc.spatial.is_region_at(token.span) {
        return Some((0, 0));
    }
    if doc.spatial.region_arch_at(token.span).is_some()
        || doc.spatial.channel_link_at(token.span).is_some()
    {
        return Some((4, 2));
    }
    if token.text == "2lal" && token.kind == Kind::Terminal {
        return Some((4, 2));
    }
    None
}

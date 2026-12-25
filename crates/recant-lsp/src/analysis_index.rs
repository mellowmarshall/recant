use crate::imports::{Graph, Source};
use crate::symbols::{Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use std::collections::HashMap;

type PatternField = (usize, Span, bool);
type RecordField = (Option<usize>, bool);

struct FileIndex {
    reachable: Vec<usize>,
    by_selection: HashMap<Span, usize>,
    by_name: HashMap<String, Vec<usize>>,
    by_owner: HashMap<String, Vec<usize>>,
    pattern_fields: HashMap<(usize, bool), PatternField>,
    record_fields: HashMap<usize, RecordField>,
}

pub(crate) struct AnalysisIndex {
    files: Vec<FileIndex>,
}

impl AnalysisIndex {
    pub(crate) fn new(graph: &Graph, indexes: &[Vec<Symbol>]) -> Self {
        let files = graph
            .files
            .iter()
            .enumerate()
            .map(|(file, source)| build_file_index(graph, file, source, &indexes[file]))
            .collect();
        Self { files }
    }

    pub(crate) fn reachable(&self, file: usize) -> &[usize] {
        self.files
            .get(file)
            .map_or(&[], |entry| entry.reachable.as_slice())
    }

    pub(crate) fn by_selection(&self, file: usize, span: Span) -> Option<usize> {
        self.files.get(file)?.by_selection.get(&span).copied()
    }

    pub(crate) fn by_name(&self, file: usize, name: &str) -> &[usize] {
        self.files
            .get(file)
            .and_then(|entry| entry.by_name.get(name))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn by_owner(&self, file: usize, owner: &str) -> &[usize] {
        self.files
            .get(file)
            .and_then(|entry| entry.by_owner.get(owner))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn pattern_field(
        &self,
        file: usize,
        index: usize,
        shorthand: bool,
    ) -> Option<PatternField> {
        self.files
            .get(file)?
            .pattern_fields
            .get(&(index, shorthand))
            .copied()
    }

    pub(crate) fn record_field(&self, file: usize, index: usize) -> Option<RecordField> {
        self.files.get(file)?.record_fields.get(&index).copied()
    }
}

fn build_file_index(graph: &Graph, file: usize, source: &Source, symbols: &[Symbol]) -> FileIndex {
    let reachable = graph.reachable(file);
    let mut by_selection = HashMap::with_capacity(symbols.len());
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::with_capacity(symbols.len());
    let mut by_owner: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, symbol) in symbols.iter().enumerate() {
        if symbol.class != Class::Impl
            && !(symbol.class == Class::Field
                && symbol
                    .owner
                    .as_deref()
                    .is_some_and(|o| o.starts_with("$tuple")))
        {
            by_selection.entry(symbol.selection).or_insert(idx);
        }
        by_name.entry(symbol.name.clone()).or_default().push(idx);
        if let Some(owner) = &symbol.owner {
            by_owner.entry(owner.clone()).or_default().push(idx);
        }
    }
    let mut pattern_fields = HashMap::new();
    let mut record_fields = HashMap::new();
    if let Some(tree) = crate::syntax_nodes::tree(source) {
        crate::syntax_nodes::walk(tree, &mut |node| {
            if node.rule == Rule::ConstStructPattern {
                let Some(owner) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
                    return;
                };
                for field in node
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::ConstFieldPattern)
                {
                    let short = field.kids.iter().find(|n| n.rule == Rule::ConstNamePattern);
                    let Some(name) = crate::const_pattern_symbols::name(field) else {
                        continue;
                    };
                    pattern_fields.insert(
                        (name.start, short.is_some()),
                        (
                            owner.end - 1,
                            source.tokens[field.start]
                                .span
                                .to(source.tokens[name.start].span),
                            short.is_some_and(|n| n.start < name.start),
                        ),
                    );
                }
            } else if node.rule == Rule::ConstRecordLiteral {
                let owner = node
                    .kids
                    .iter()
                    .find(|n| n.rule == Rule::Identifier)
                    .map(|n| n.end - 1);
                for field in node
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::ConstRecordField)
                {
                    record_fields.insert(field.start, (owner, field.end == field.start + 1));
                }
            }
        });
    }
    FileIndex {
        reachable,
        by_selection,
        by_name,
        by_owner,
        pattern_fields,
        record_fields,
    }
}

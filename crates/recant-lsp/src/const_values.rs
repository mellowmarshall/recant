use crate::analysis::{Analysis, Resolved, deep};
use crate::imports::Graph;
use crate::symbols::{Class, Symbol};
use crate::utf16::file_path;
use recant_ast::span::Span;
use recant_syntax::const_typed::TypedConst;
use recant_syntax::const_values as syntax_consts;
use std::cell::{Ref, RefCell};
use std::collections::BTreeMap;

type RootConsts = (BTreeMap<String, String>, Vec<TypedConst>);

pub(crate) struct Cache {
    call_values: RefCell<Option<BTreeMap<Span, String>>>,
    root: RefCell<Option<RootConsts>>,
    imported: RefCell<Vec<Option<BTreeMap<String, String>>>>,
}

impl Cache {
    pub(crate) fn new(files: usize) -> Self {
        Self {
            call_values: RefCell::new(None),
            root: RefCell::new(None),
            imported: RefCell::new((1..files).map(|_| None).collect()),
        }
    }

    pub(crate) fn call_value(
        &self,
        graph: &Graph,
        indexes: &[Vec<Symbol>],
        span: Span,
    ) -> Option<String> {
        if self.call_values.borrow().is_none() {
            let has_const_fn = indexes
                .iter()
                .flatten()
                .any(|symbol| symbol.class == Class::ConstFunction);
            let computed = if has_const_fn {
                deep(|| {
                    let root = &graph.files[0];
                    let path = file_path(&root.uri);
                    let read = |path: &std::path::Path| graph.read(path);
                    let sites = syntax_consts::call_sites(path.as_deref(), &root.text, &read);
                    sites.unwrap_or_default()
                })
            } else {
                BTreeMap::new()
            };
            *self.call_values.borrow_mut() = Some(computed);
        }
        self.call_values
            .borrow()
            .as_ref()
            .and_then(|values| values.get(&span).cloned())
    }

    fn ensure_root(&self, graph: &Graph, indexes: &[Vec<Symbol>], clean: bool) {
        if self.root.borrow().is_some() {
            return;
        }
        let computed = if clean
            && indexes
                .first()
                .is_some_and(|symbols| symbols.iter().any(|symbol| symbol.class == Class::Const))
        {
            deep(|| read_root(graph))
        } else {
            (BTreeMap::new(), Vec::new())
        };
        *self.root.borrow_mut() = Some(computed);
    }

    pub(crate) fn const_value(
        &self,
        graph: &Graph,
        indexes: &[Vec<Symbol>],
        clean: bool,
        file: usize,
        name: &str,
    ) -> Option<String> {
        if !clean {
            return None;
        }
        if file == 0 {
            self.ensure_root(graph, indexes, clean);
            return self
                .root
                .borrow()
                .as_ref()
                .and_then(|(values, _)| values.get(name).cloned());
        }
        let slot = file.checked_sub(1)?;
        let missing = self
            .imported
            .borrow()
            .get(slot)
            .is_some_and(Option::is_none);
        if missing {
            let values = deep(|| read_file(graph, file));
            if let Some(entry) = self.imported.borrow_mut().get_mut(slot) {
                *entry = Some(values);
            }
        }
        self.imported
            .borrow()
            .get(slot)
            .and_then(Option::as_ref)
            .and_then(|values| values.get(name).cloned())
    }

    pub(crate) fn const_types(
        &self,
        graph: &Graph,
        indexes: &[Vec<Symbol>],
        clean: bool,
    ) -> Ref<'_, [TypedConst]> {
        self.ensure_root(graph, indexes, clean);
        Ref::map(self.root.borrow(), |data| match data.as_ref() {
            Some((_, types)) => types.as_slice(),
            None => &[],
        })
    }
}

fn read_root(graph: &Graph) -> RootConsts {
    let file = &graph.files[0];
    let path = file_path(&file.uri);
    let read = |path: &std::path::Path| graph.read(path);
    let values = syntax_consts::read_typed(path.as_deref(), &file.text, &read);
    values.unwrap_or_default()
}

fn read_file(graph: &Graph, index: usize) -> BTreeMap<String, String> {
    let Some(file) = graph.files.get(index) else {
        return BTreeMap::new();
    };
    let path = file_path(&file.uri);
    let read = |path: &std::path::Path| graph.read(path);
    let values = syntax_consts::read(path.as_deref(), &file.text, &read);
    values.unwrap_or_default()
}

pub(crate) fn value(doc: &Analysis, hit: &Resolved<'_>) -> Option<String> {
    if hit.symbol.class != Class::Const {
        return None;
    }
    let name = match &hit.symbol.owner {
        Some(owner) => format!("{owner}::{}", hit.symbol.name),
        None => hit.symbol.name.clone(),
    };
    doc.const_value(hit.file, &name)
}

pub(crate) fn hint(doc: &Analysis, node: &recant_syntax::engine::Cst) -> Option<(usize, String)> {
    use recant_syntax::grammar::Rule;
    use recant_syntax::lexer::Kind;
    let tokens = &doc.graph.files[0].tokens;
    let name = node.kids.iter().find(|n| n.rule == Rule::Identifier)?;
    let assign = tokens[node.start..node.end]
        .iter()
        .position(|t| t.text == "=")?
        + node.start;
    let mut expr = &tokens[assign + 1..node.end];
    if expr.last().is_some_and(|t| t.text == ";") {
        expr = &expr[..expr.len() - 1];
    }
    let scalar = |token: &recant_syntax::lexer::Token| {
        matches!(
            token.kind,
            Kind::Number(_) | Kind::WideNumber(_) | Kind::Character(_)
        ) || matches!(token.text.as_str(), "true" | "false")
    };
    if matches!(expr, [v] if scalar(v))
        || matches!(expr, [minus, v] if minus.text == "-" && scalar(v))
    {
        return None;
    }
    let hit = doc.resolve(0, name.end - 1)?;
    Some((expr.last()?.span.end, value(doc, &hit)?))
}

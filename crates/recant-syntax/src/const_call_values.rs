use crate::const_fn_eval::Evaluator;
use crate::engine::Cst;
use crate::file_context::{FileContext, ReadImport};
use crate::grammar::Rule;
use crate::read::Reader;
use crate::structs::{self, StructLayout};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

pub(crate) fn read(
    path: Option<&Path>,
    src: &str,
    read: &ReadImport<'_>,
) -> Result<BTreeMap<Span, String>, Vec<Diagnostic>> {
    crate::imports_span::Origins::around(|origins| {
        let parsed = crate::parse::parse_tokens(src, true)?;
        let original_tree = parsed.tree.clone();
        let original_tokens = parsed.tokens.clone();
        let (mut tokens, mut tree) = (parsed.tokens, parsed.tree);
        let imports = Reader::new(&tokens)
            .import_decls(&tree)
            .map_err(|d| vec![d])?;
        let mut errors = Vec::new();
        let mut modules = if let Some(path) = path {
            let file = FileContext::new(path, read).map_err(|d| vec![d])?;
            let (modules, found) = crate::imports_load::load_graph(&file, &imports);
            errors.extend(found);
            modules
        } else {
            Vec::new()
        };
        if !errors.is_empty() {
            return Err(errors);
        }
        crate::const_generic_types::prepare(&mut tree, &mut tokens, &mut modules)?;
        let mut initial = if imports.is_empty() {
            crate::impl_methods::definitions(&mut tree, &mut tokens).map_err(|d| vec![d])?;
            StructLayout::default()
        } else {
            crate::const_generic_impls::lower_modules(&mut tree, &mut tokens, &mut modules)?;
            let layout = crate::imports_decls::resolve_module_decls(&mut modules, &mut errors);
            *origins = crate::imports_span::Origins::of(&modules);
            layout
        };
        initial.aliases = crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial)
            .map_err(|d| vec![d])?;
        let reader = Reader::new(&tokens);
        let decls = crate::read_decl::header_kids(&tree, Rule::Declaration)
            .into_iter()
            .map(|d| reader.top_decl(d))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|d| vec![d])?;
        let (_, _, layout) = structs::build_decls(&decls, &HashSet::new(), initial, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        let mut values = BTreeMap::new();
        let mut steps = 0;
        collect(
            &original_tree,
            &original_tokens,
            &layout,
            &layout,
            None,
            &mut steps,
            &mut values,
        );
        Ok(values)
    })
}

fn collect(
    node: &Cst,
    tokens: &[crate::lexer::Token],
    layout: &StructLayout,
    globals: &StructLayout,
    owner: Option<&str>,
    steps: &mut usize,
    values: &mut BTreeMap<Span, String>,
) {
    if *steps >= crate::const_fn::MAX_CONST_STEPS {
        return;
    }
    let named;
    let owner = if node.rule == Rule::ImplBlock {
        named = crate::read::kids(node, Rule::Identifier)
            .first()
            .and_then(|id| Reader::new(tokens).name(id).ok());
        named.as_ref().map(|name| name.text.as_str())
    } else {
        owner
    };
    let mut scoped;
    let layout = if matches!(node.rule, Rule::Procedure | Rule::ConstFunction) {
        scoped = layout.clone();
        mask_bindings(node, tokens, &mut scoped);
        &scoped
    } else {
        layout
    };
    if node.rule == Rule::ConstCall
        && let Some(close) = node
            .kids
            .iter()
            .position(|n| n.rule == Rule::RightParenthesis)
    {
        let mut call = node.clone();
        call.kids.truncate(close + 1);
        call.end = node.kids[close].end;
        evaluate(&call, tokens, layout, globals, owner, steps, values);
        for suffix in &node.kids[close + 1..] {
            call.kids.push(suffix.clone());
            call.end = suffix.end;
            if suffix.rule == Rule::ConstMethodSuffix {
                evaluate(&call, tokens, layout, globals, owner, steps, values);
            }
        }
    }
    for child in &node.kids {
        collect(child, tokens, layout, globals, owner, steps, values);
    }
}

fn evaluate(
    call: &Cst,
    tokens: &[crate::lexer::Token],
    layout: &StructLayout,
    globals: &StructLayout,
    owner: Option<&str>,
    steps: &mut usize,
    values: &mut BTreeMap<Span, String>,
) {
    if *steps >= crate::const_fn::MAX_CONST_STEPS {
        return;
    }
    let read = match owner {
        Some(owner)
            if tokens[call.start..call.end]
                .iter()
                .any(|t| t.text == "Self") =>
        {
            let mut call = call.clone();
            let mut owned = tokens.to_vec();
            crate::assoc_consts::self_references(&mut call, &mut owned, owner);
            Reader::new(&owned).const_call(&call)
        }
        _ => Reader::new(tokens).const_call(call),
    };
    let Ok(expr) = read else {
        return;
    };
    if !expr.is_closed(layout)
        && crate::const_fn_check::expr(&expr, layout, &crate::const_fn_check::Locals::new(), 0)
            .is_err()
    {
        return;
    }
    let crate::const_expr::ConstExpr::Call(name, ..) = &expr else {
        return;
    };
    let Some(token) = tokens.iter().rev().find(|t| {
        name.span.start <= t.span.start
            && t.span.end <= name.span.end
            && t.kind == crate::lexer::Kind::Identifier
    }) else {
        return;
    };
    let mut evaluator = Evaluator::new(globals);
    evaluator.steps = *steps;
    let result = evaluator.expr(&expr);
    *steps = evaluator.steps;
    if let Ok(value) = result {
        values.insert(token.span, crate::const_values::display(layout, &value, 0));
    }
}

fn mask_bindings(node: &Cst, tokens: &[crate::lexer::Token], layout: &mut StructLayout) {
    if matches!(
        node.rule,
        Rule::VariableDeclaration
            | Rule::ArrayDeclaration
            | Rule::StructDeclaration
            | Rule::EnumDeclaration
            | Rule::ConstNamePattern
            | Rule::Parameter
            | Rule::ConstFunctionParameter
            | Rule::ConstReceiverParameter
            | Rule::ConstParameter
            | Rule::ConstLet
            | Rule::ConstFor
            | Rule::LocalStatement
            | Rule::LetStatement
            | Rule::ForStatement
    ) {
        for child in &node.kids {
            if matches!(child.rule, Rule::Identifier | Rule::ConstNamePattern) {
                let name = &tokens[child.start].text;
                if name == "_" {
                    if !matches!(
                        node.rule,
                        Rule::ConstNamePattern
                            | Rule::ConstFunctionParameter
                            | Rule::ConstLet
                            | Rule::ConstFor
                    ) && child.rule != Rule::ConstNamePattern
                    {
                        layout.consts.remove(name);
                        layout.const_exprs.remove(name);
                        layout.bound_underscore = true;
                    }
                } else {
                    layout.consts.remove(name);
                    layout.const_exprs.remove(name);
                }
            }
        }
    }
    for child in &node.kids {
        mask_bindings(child, tokens, layout);
    }
}

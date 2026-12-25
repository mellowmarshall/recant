use crate::analysis::Analysis;
use crate::cleanup_actions::Edit;
use crate::const_receiver::Receiver;
use recant_syntax::const_typed::{ConstShape, ConstType};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

const TITLE: &str = "Add explicit type annotation";

fn scalar(ty: ConstType) -> &'static str {
    match ty {
        ConstType::Bool => "bool",
        ConstType::I8 => "i8",
        ConstType::U8 => "u8",
        ConstType::I16 => "i16",
        ConstType::U16 => "u16",
        ConstType::I32 => "i32",
        ConstType::U32 => "u32",
        ConstType::I64 => "i64",
        ConstType::U64 => "u64",
    }
}

fn render(shape: &ConstShape) -> String {
    match shape {
        ConstShape::Scalar(ty) => scalar(*ty).to_owned(),
        ConstShape::Array(element, len) => format!("[{}; {len}]", render(element)),
        ConstShape::Tuple(items) => {
            let items: Vec<_> = items.iter().map(render).collect();
            format!("({})", items.join(", "))
        }
        ConstShape::Struct(name, _) | ConstShape::Enum(name) => name.clone(),
    }
}

fn boolean(tokens: &[recant_syntax::lexer::Token]) -> bool {
    let generic = tokens.iter().any(|t| t.text == "::");
    match tokens {
        [word] => matches!(word.text.as_str(), "true" | "false"),
        [not, ..] if not.text == "!" => true,
        _ => tokens.iter().any(|t| match t.text.as_str() {
            "==" | "!=" | "<=" | ">=" | "&&" | "||" => true,
            "<" | ">" => !generic,
            _ => false,
        }),
    }
}

pub(crate) fn edits(doc: &Analysis, tree: &Cst, out: &mut Vec<Edit>) {
    let tokens = &doc.graph.files[0].tokens;
    if !recant_syntax::edition::is_modern(tokens) {
        return;
    }
    crate::syntax_nodes::walk(tree, &mut |node| {
        if node.rule != Rule::ConstDeclaration
            || node
                .kids
                .iter()
                .any(|n| matches!(n.rule, Rule::Colon | Rule::ModernType))
        {
            return;
        }
        let Some(name) = node.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            return;
        };
        let Some(value) = node
            .kids
            .iter()
            .find(|n| matches!(n.rule, Rule::Expression | Rule::ConstArrayValue))
        else {
            return;
        };
        let token = &tokens[name.start];
        let top = doc
            .resolve(0, name.start)
            .is_some_and(|hit| hit.file == 0 && hit.symbol.top_level());
        let bytes = crate::const_receiver::receiver(doc, value.end - 1, token.span.start)
            == Some(Receiver::Bytes);
        if !top || bytes {
            return;
        }
        let const_types = doc.const_types();
        if let Some(typed) = const_types.iter().find(|c| c.name == token.text) {
            let ty = match typed.shape {
                ConstShape::Scalar(ConstType::U32) if boolean(&tokens[value.start..value.end]) => {
                    "bool".to_owned()
                }
                ref shape => render(shape),
            };
            out.push(Edit {
                span: token.span,
                replacement: format!("{}: {ty}", token.text),
                title: TITLE,
            });
        }
    });
}

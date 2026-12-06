use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn child(node: &Cst, rule: Rule) -> Option<&Cst> {
    node.kids.iter().find(|n| n.rule == rule)
}

fn place(tokens: &[Token], node: &Cst) -> bool {
    node.rule == Rule::Place && !tokens[node.start..node.end].iter().any(|t| t.text == "[")
}

pub(crate) fn zero(tokens: &[Token], node: &Cst) -> bool {
    if node.rule != Rule::Update {
        return false;
    }
    let (Some(target), Some(expr)) = (child(node, Rule::Place), child(node, Rule::Expression))
    else {
        return false;
    };
    if !place(tokens, target)
        || !matches!(
            tokens[target.end].text.as_str(),
            "+=" | "-=" | "^=" | "rotl=" | "rotr="
        )
    {
        return false;
    }
    let words: Vec<_> = tokens[expr.start..expr.end]
        .iter()
        .filter(|t| !matches!(t.text.as_str(), "(" | ")"))
        .collect();
    words.first().is_some_and(|t| t.kind == Kind::Number(0)) && words[1..].chunks(2).all(|cast| {
        matches!(cast, [keyword, ty] if keyword.text == "as" && matches!(ty.text.as_str(), "u8" | "i8" | "u16" | "i16" | "u32" | "i32" | "u64" | "i64"))
    })
}

fn total(tokens: &[Token], expr: &Cst) -> bool {
    if tokens[expr.start..expr.end].iter().any(|t| {
        matches!(
            t.text.as_str(),
            "/" | "%" | "/$" | "%$" | "[" | "cant" | "recant" | "call" | "uncall"
        )
    }) {
        return false;
    }
    let mut nodes = vec![expr];
    while let Some(node) = nodes.pop() {
        if node.rule == Rule::Primary
            && node.kids.first().is_none_or(|n| {
                !matches!(
                    n.rule,
                    Rule::Number
                        | Rule::Place
                        | Rule::RecordFieldRead
                        | Rule::LeftParenthesis
                        | Rule::ScalarLimit
                        | Rule::CharacterLiteral
                )
            })
        {
            return false;
        }
        nodes.extend(&node.kids);
    }
    true
}

pub(crate) fn inverse(tokens: &[Token], a: &Cst, b: &Cst) -> bool {
    let targets = |n: &Cst| {
        n.kids
            .iter()
            .filter(|p| p.rule == Rule::Place)
            .cloned()
            .collect::<Vec<_>>()
    };
    let (ap, bp) = (targets(a), targets(b));
    if ap.iter().chain(&bp).any(|p| !place(tokens, p)) {
        return false;
    }
    let same = |a: &Cst, b: &Cst| {
        tokens[a.start..a.end]
            .iter()
            .map(|t| &t.text)
            .eq(tokens[b.start..b.end].iter().map(|t| &t.text))
    };
    match (a.rule, b.rule, ap.as_slice(), bp.as_slice()) {
        (Rule::Update, Rule::Update, [x], [y]) if same(x, y) => {
            let (Some(ae), Some(be)) = (child(a, Rule::Expression), child(b, Rule::Expression))
            else {
                return false;
            };
            matches!(
                (tokens[x.end].text.as_str(), tokens[y.end].text.as_str()),
                ("+=", "-=")
                    | ("-=", "+=")
                    | ("^=", "^=")
                    | ("rotl=", "rotr=")
                    | ("rotr=", "rotl=")
            ) && same(ae, be)
                && total(tokens, ae)
        }
        (Rule::Swap, Rule::Swap, [x, y], [z, w]) => {
            (same(x, z) && same(y, w)) || (same(x, w) && same(y, z))
        }
        _ => false,
    }
}

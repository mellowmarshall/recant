use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) struct Surface<'a> {
    pub(crate) text: &'a str,
    pub(crate) tokens: &'a [Token],
}

impl<'a> Surface<'a> {
    pub(crate) fn span(&self, node: &Cst) -> Span {
        Span::new(
            self.tokens[node.start].span.start,
            self.tokens[node.end - 1].span.end,
        )
    }

    pub(crate) fn slice(&self, node: &Cst) -> &'a str {
        let span = self.span(node);
        &self.text[span.start..span.end]
    }

    pub(crate) fn trimmed(&self, start: usize, end: usize) -> (usize, usize) {
        let selected = &self.text[start..end];
        let start = end - selected.trim_start().len();
        let body = self.text[start..end].trim_end();
        let body = body.strip_suffix(';').unwrap_or(body).trim_end();
        (start, start + body.len())
    }

    pub(crate) fn aligned<'t>(&self, root: &'t Cst, start: usize, end: usize) -> Vec<&'t Cst> {
        let mut found = Vec::new();
        self.visit(root, &mut |block| {
            let statements = statements(block);
            let first = statements.iter().position(|s| self.span(s).start == start);
            let last = statements.iter().position(|s| self.span(s).end == end);
            if let (Some(first), Some(last)) = (first, last)
                && first <= last
            {
                found = statements[first..=last].to_vec();
            }
        });
        found
    }

    pub(crate) fn innermost<'t>(&self, root: &'t Cst, offset: usize) -> Option<&'t Cst> {
        let mut found: Option<&'t Cst> = None;
        self.visit(root, &mut |block| {
            for statement in statements(block) {
                let span = self.span(statement);
                if span.start <= offset
                    && offset <= span.end
                    && found.is_none_or(|best| {
                        let best = self.span(best);
                        span.end - span.start <= best.end - best.start
                    })
                {
                    found = Some(statement);
                }
            }
        });
        found
    }

    pub(crate) fn indent(&self, offset: usize) -> &'a str {
        let line = self.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let rest = &self.text[line..offset];
        &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
    }

    pub(crate) fn shifted(&self, span: Span, indent: &str) -> String {
        let base = self.indent(span.start);
        let mut output = String::new();
        for (index, line) in self.text[span.start..span.end].split('\n').enumerate() {
            if index > 0 {
                output.push('\n');
            }
            let line = if index == 0 {
                line
            } else {
                line.strip_prefix(base)
                    .unwrap_or_else(|| line.trim_start_matches([' ', '\t']))
            };
            if !line.trim().is_empty() {
                output.push_str(indent);
                output.push_str(line);
            }
        }
        output
    }

    fn visit<'t>(&self, node: &'t Cst, visit: &mut impl FnMut(&'t Cst)) {
        if node.rule == Rule::Statements {
            visit(node);
        }
        for child in &node.kids {
            self.visit(child, visit);
        }
    }
}

pub(crate) fn statements(block: &Cst) -> Vec<&Cst> {
    block
        .kids
        .iter()
        .filter(|node| node.rule == Rule::Statement && node.start < node.end)
        .collect()
}

pub(crate) fn holds(node: &Cst, rules: &[Rule]) -> bool {
    rules.contains(&node.rule) || node.kids.iter().any(|child| holds(child, rules))
}

pub(crate) const IRREVERSIBLE: [Rule; 6] = [
    Rule::BurnStatement,
    Rule::ParkStatement,
    Rule::WakeStatement,
    Rule::InExchStatement,
    Rule::InEndStatement,
    Rule::OutCommitStatement,
];

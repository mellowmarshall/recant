use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

mod ed2027_fmt;

#[derive(Clone, Copy)]
pub(crate) struct Placement {
    line: i32,
    leading: i32,
    pub(crate) tight_left: bool,
    pub(crate) space_left: bool,
    pub(crate) prefix: bool,
    pub(crate) blank_before: bool,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            line: -1,
            leading: -1,
            tight_left: false,
            space_left: false,
            prefix: false,
            blank_before: false,
        }
    }
}

impl Placement {
    pub(crate) fn line(self) -> Option<usize> {
        usize::try_from(self.line).ok()
    }

    pub(crate) fn leading(self) -> Option<usize> {
        usize::try_from(self.leading).ok()
    }

    fn set_line(&mut self, depth: usize) {
        self.line = i32::try_from(depth).expect("layout depth fits in i32");
    }

    fn set_leading(&mut self, depth: usize) {
        self.leading = i32::try_from(depth).expect("layout depth fits in i32");
    }
}

pub(crate) struct Layout<'a> {
    source: &'a str,
    tokens: &'a [Token],
    modern: bool,
    pub(crate) at: Vec<Placement>,
}

impl<'a> Layout<'a> {
    pub(crate) fn new(source: &'a str, tokens: &'a [Token], tree: &Cst) -> Self {
        let mut layout = Self {
            source,
            tokens,
            modern: recant_syntax::edition::is_modern(tokens),
            at: vec![Placement::default(); tokens.len()],
        };
        layout.visit(tree, 0);
        layout
    }

    fn line(&mut self, at: usize, depth: usize) {
        self.at[at].set_line(depth);
    }

    fn boundary(&mut self, at: usize, depth: usize) {
        self.line(at, depth);
        self.at[at].set_leading(depth + 1);
    }

    fn visit(&mut self, node: &Cst, depth: usize) {
        if self.modern && self.modern_layout(node, depth) {
            return;
        }
        match node.rule {
            Rule::ModuleHeader => self.header(node),
            Rule::Procedure => self.procedure(node),
            Rule::StructDefinition => self.structure(node, depth),
            Rule::EnumDefinition => self.enum_definition(node, depth),
            Rule::MatchStatement => {
                for arm in node.kids.iter().filter(|arm| arm.rule == Rule::MatchArm) {
                    self.line(arm.start, depth + 1);
                    self.block(arm, depth + 1);
                }
                self.boundary(node.end - 1, depth);
            }
            Rule::Statements => {
                for stmt in node.kids.iter().filter(|kid| kid.rule == Rule::Statement) {
                    self.line(stmt.start, depth);
                    self.visit(stmt, depth);
                }
            }
            Rule::IfStatement
            | Rule::LoopStatement
            | Rule::LocalStatement
            | Rule::ForStatement
            | Rule::WithStatement => self.block(node, depth),
            Rule::Attribute => {
                self.at[node.start + 3].tight_left = true;
                self.children(node, depth);
            }
            Rule::ArgumentList | Rule::ParameterList | Rule::TupleVariant | Rule::TuplePattern => {
                self.at[node.start].tight_left = true;
                self.children(node, depth);
            }
            Rule::Parameter | Rule::ReceiverParameter | Rule::Argument => {
                if let Some(prefix) = node.kids.iter().find(|k| k.rule == Rule::And) {
                    self.at[prefix.start].prefix = true;
                }
                self.children(node, depth);
            }
            Rule::ConstUnary | Rule::ScalarPatternAtom if node.kids.len() == 2 => {
                self.at[node.start].prefix = true;
                self.children(node, depth);
            }
            Rule::PrefixOperator => self.at[node.start].prefix = true,
            Rule::ExclusiveRange => {
                self.at[node.start].prefix = true;
                self.at[node.start].tight_left = true;
            }
            Rule::OldValue | Rule::DeclassifyValue | Rule::ByteLength => {
                self.at[node.start + 1].tight_left = true;
                self.children(node, depth);
            }
            Rule::LaneOperation => {
                self.at[node.start + 3].tight_left = true;
                self.children(node, depth);
            }
            _ => self.children(node, depth),
        }
    }

    fn children(&mut self, node: &Cst, depth: usize) {
        for child in &node.kids {
            self.visit(child, depth);
        }
    }

    fn header(&mut self, node: &Cst) {
        let mut last_bare = false;
        for decl in &node.kids {
            let bare = matches!(decl.kids.as_slice(), [var] if var.rule == Rule::VariableDeclaration && var.end == var.start + 1);
            if !bare || !last_bare {
                self.line(decl.start, 0);
            }
            if decl.rule == Rule::EditionDeclaration
                && let Some(next) = self.at.get_mut(decl.end)
            {
                next.blank_before = true;
            }
            self.visit(decl, 0);
            last_bare = bare;
        }
    }

    fn procedure(&mut self, node: &Cst) {
        self.line(node.start, 0);
        for child in &node.kids {
            let depth = match child.rule {
                Rule::Attribute => {
                    self.line(child.start, 0);
                    self.line(child.end, 0);
                    0
                }
                Rule::ContractClause => {
                    self.line(child.start, 1);
                    1
                }
                Rule::Statements => 1,
                _ => 0,
            };
            self.visit(child, depth);
        }
    }

    fn structure(&mut self, node: &Cst, depth: usize) {
        let fields = node
            .kids
            .iter()
            .find(|kid| kid.rule == Rule::FieldList)
            .expect("struct definition has a field list");
        if self.broken(fields.start - 1, fields.end) {
            for field in fields
                .kids
                .iter()
                .filter(|kid| kid.rule == Rule::FieldDeclaration)
            {
                self.line(field.start, depth + 1);
            }
            self.boundary(fields.end, depth);
        }
        self.children(node, depth);
    }

    fn enum_definition(&mut self, node: &Cst, depth: usize) {
        let brace = (node.start..node.end)
            .find(|&at| self.tokens[at].text == "{")
            .expect("enum definition has a body");
        if self.broken(brace, node.end - 1) {
            for variant in node
                .kids
                .iter()
                .filter(|variant| variant.rule == Rule::EnumVariant)
            {
                self.line(variant.start, depth + 1);
                for record in variant
                    .kids
                    .iter()
                    .filter(|kid| kid.rule == Rule::RecordVariant)
                {
                    self.record_variant(record, depth + 1);
                }
            }
            self.boundary(node.end - 1, depth);
        }
        self.children(node, depth);
    }

    fn record_variant(&mut self, node: &Cst, depth: usize) {
        if !self.broken(node.start, node.end - 1) {
            return;
        }
        self.record_variant_fields(node, depth + 1);
        self.boundary(node.end - 1, depth);
    }

    fn record_variant_fields(&mut self, node: &Cst, depth: usize) {
        for kid in &node.kids {
            match kid.rule {
                Rule::FieldList => self.record_variant_fields(kid, depth),
                Rule::VariantField | Rule::FieldDeclaration => self.line(kid.start, depth),
                _ => {}
            }
        }
    }

    fn broken(&self, open: usize, close: usize) -> bool {
        let from = self.tokens[open].span.end;
        let to = self.tokens[close].span.start;
        let bytes = &self.source.as_bytes()[from..to];
        bytes.iter().any(|&b| matches!(b, b'\r' | b'\n'))
    }

    fn breaks_before(&self, at: usize) -> bool {
        self.broken(at - 1, at)
    }

    fn block(&mut self, node: &Cst, depth: usize) {
        let mut body = None;
        let mut clauses = false;
        for child in &node.kids {
            match child.rule {
                Rule::Statements => {
                    if body.is_some() || clauses {
                        self.boundary(child.start - 1, depth);
                    }
                    self.visit(child, depth + 1);
                    body = Some(child);
                }
                Rule::LoopClause => {
                    self.line(child.start, depth + 1);
                    self.visit(child, depth + 1);
                    clauses = true;
                }
                _ => self.visit(child, depth),
            }
        }
        let last = body.expect("block has a statement list");
        self.boundary(last.end, depth);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_is_compact_and_round_trips_depths() {
        assert_eq!(std::mem::size_of::<Placement>(), 12);
        let mut place = Placement::default();
        assert_eq!(place.line(), None);
        assert_eq!(place.leading(), None);
        assert!(!place.tight_left);
        assert!(!place.space_left);
        assert!(!place.prefix);
        assert!(!place.blank_before);
        place.set_line(0);
        place.set_leading(17);
        assert_eq!(place.line(), Some(0));
        assert_eq!(place.leading(), Some(17));
    }

    #[test]
    fn broken_record_variant_formats_each_field_on_its_own_line() {
        let source = concat!(
            "enum E {\n  I,\n  A {\n u8 a,\n u8 b\n }\n}\n",
            "E s\nprocedure main\n  skip\n"
        );
        let expected = concat!(
            "enum E {\n  I,\n  A {\n    u8 a,\n    u8 b\n  }\n}\n",
            "E s\nprocedure main\n  skip\n"
        );
        assert_eq!(crate::format_str(source).unwrap(), expected);
    }
}

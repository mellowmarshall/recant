use super::Layout;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Layout<'_> {
    pub(super) fn modern_layout(&mut self, node: &Cst, depth: usize) -> bool {
        match node.rule {
            Rule::ModernArrayType | Rule::ConstArrayLiteral => {
                self.at[node.start].space_left = node.start > 0
                    && !matches!(self.tokens[node.start - 1].text.as_str(), "[" | "(");
                self.children(node, depth);
            }
            Rule::ConstParameters | Rule::ConstArguments | Rule::TypeConstArguments => {
                let open = node.start + usize::from(node.rule == Rule::ConstArguments);
                self.at[open].tight_left = true;
                self.at[open].prefix = true;
                self.at[node.end - 1].tight_left = true;
                self.children(node, depth);
            }
            Rule::ImplBlock => {
                self.line(node.start, depth);
                for child in &node.kids {
                    if child.rule == Rule::ConstDeclaration {
                        self.line(child.start, depth + 1);
                    }
                    self.visit(
                        child,
                        depth
                            + usize::from(matches!(
                                child.rule,
                                Rule::Procedure | Rule::ConstDeclaration
                            )),
                    );
                }
                self.boundary(node.end - 1, depth);
            }
            Rule::ModuleHeader => self.modern_header(node),
            Rule::Procedure
            | Rule::IfStatement
            | Rule::ModernIfLet
            | Rule::LoopStatement
            | Rule::LocalStatement
            | Rule::ForStatement
            | Rule::WithStatement
            | Rule::MatchArm => {
                if node.rule == Rule::Procedure {
                    self.line(node.start, depth);
                }
                for child in &node.kids {
                    if node.rule == Rule::ForStatement && child.rule == Rule::Dot {
                        self.at[child.start + 2].tight_left = true;
                    }
                    if node.rule == Rule::Procedure && child.rule == Rule::Attribute {
                        self.line(child.start, depth);
                        self.line(child.end, depth);
                    }
                    if child.rule == Rule::Statements {
                        self.modern_block(child, depth);
                    } else {
                        self.visit(child, depth);
                    }
                }
            }
            Rule::MatchStatement => {
                for arm in node.kids.iter().filter(|k| k.rule == Rule::MatchArm) {
                    self.line(arm.start, depth + 1);
                    self.visit(arm, depth + 1);
                }
                if node.kids.iter().any(|k| k.rule == Rule::MatchArm) {
                    self.boundary(node.end - 1, depth);
                } else {
                    self.at[node.end - 1].tight_left = true;
                }
            }
            Rule::RecordPattern => {
                for child in &node.kids {
                    if child.rule == Rule::ExclusiveRange {
                        self.at[child.start].space_left = true;
                    } else {
                        self.visit(child, depth);
                    }
                }
            }
            Rule::ExclusiveRange | Rule::InclusiveRange => {
                self.at[node.start].prefix = true;
                self.at[node.start].tight_left = true;
            }
            Rule::ArrayDeclaration | Rule::TypeAlias => {
                for i in node.start + 1..node.end {
                    if self.tokens[i].text == "["
                        && matches!(
                            self.tokens[i - 1].text.as_str(),
                            ":" | "mut" | "secret" | "="
                        )
                    {
                        self.at[i].space_left = true;
                    }
                }
                self.children(node, depth);
            }
            _ => return false,
        }
        true
    }

    fn modern_header(&mut self, node: &Cst) {
        for decl in &node.kids {
            self.line(decl.start, 0);
            if decl.rule == Rule::EditionDeclaration {
                let next = decl.end
                    + self.tokens[decl.end..]
                        .iter()
                        .take_while(|t| t.text == ";")
                        .count();
                if let Some(place) = self.at.get_mut(next) {
                    place.blank_before = true;
                }
            }
            self.visit(decl, 0);
        }
    }

    fn modern_block(&mut self, node: &Cst, depth: usize) {
        if node.kids.first().is_none_or(|k| k.rule != Rule::LeftBrace) {
            for stmt in &node.kids {
                self.visit(stmt, depth);
            }
            return;
        }
        let open = self.tokens[node.start].span.end;
        let close = self.tokens[node.end - 1].span.start;
        if node.kids.iter().any(|k| k.rule == Rule::Statement)
            || self.source[open..close].contains("//")
        {
            self.visit(node, depth + 1);
            self.boundary(node.end - 1, depth);
        } else {
            self.at[node.end - 1].tight_left = true;
        }
    }
}

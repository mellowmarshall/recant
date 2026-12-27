use super::Layout;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

impl Layout<'_> {
    pub(super) fn modern_layout(&mut self, node: &Cst, depth: usize) -> bool {
        match node.rule {
            Rule::ModernSimdType => {
                self.at[node.start + 1].tight_left = true;
                self.at[node.start + 1].prefix = true;
                self.at[node.end - 1].tight_left = true;
                self.children(node, depth);
            }
            Rule::FixedMul
            | Rule::SimdSplat
            | Rule::SwapStatement
            | Rule::LaneRotateStatement
            | Rule::SwapLanesStatement => {
                self.at[node.start + 1].tight_left = true;
                self.children(node, depth);
            }
            Rule::ModernArrayType | Rule::ConstArrayLiteral | Rule::ConstArrayPattern => {
                self.at[node.start].space_left = node.start > 0
                    && !matches!(self.tokens[node.start - 1].text.as_str(), "[" | "(" | "<");
                self.children(node, depth);
            }
            Rule::ConstParameters | Rule::ConstArguments | Rule::TypeConstArguments => {
                let open = node.start + usize::from(node.rule == Rule::ConstArguments);
                self.at[open].tight_left = true;
                self.at[open].prefix = true;
                self.at[node.end - 1].tight_left = true;
                self.children(node, depth);
            }
            Rule::ChannelDeclaration => {
                self.line(node.start, depth);
                for child in &node.kids {
                    match child.rule {
                        Rule::Less => {
                            self.at[child.start].tight_left = true;
                            self.at[child.start].prefix = true;
                        }
                        Rule::ConstWord => self.channel_capacity(child, depth),
                        Rule::Greater => {
                            let prev_ends_gt =
                                child.start > 0 && self.tokens[child.start - 1].text.ends_with('>');
                            self.at[child.start].tight_left = !prev_ends_gt;
                        }
                        _ => self.visit(child, depth),
                    }
                }
            }
            Rule::RegionDefinition | Rule::TraitDefinition => self.item_block(node, depth),
            Rule::TraitConstItem
            | Rule::ImplTraitHeader
            | Rule::TypeParameter
            | Rule::TraitBounds
            | Rule::TraitBound => {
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
                                Rule::Procedure | Rule::ConstDeclaration | Rule::ConstFunction
                            )),
                    );
                }
                self.boundary(node.end - 1, depth);
            }
            Rule::ChannelStatement | Rule::ConstAssert | Rule::ConstAssertStatement => {
                self.children(node, depth);
            }
            Rule::ModuleHeader => self.modern_header(node),
            Rule::ConstFunction
            | Rule::TraitConstFnItem
            | Rule::TraitMethodItem
            | Rule::ConstIf
            | Rule::ConstIfExpression
            | Rule::ConstFor
            | Rule::ConstWhile
            | Rule::Procedure
            | Rule::LawDefinition
            | Rule::ProofDefinition
            | Rule::IfStatement
            | Rule::ModernIfLet
            | Rule::LoopStatement
            | Rule::LocalStatement
            | Rule::ForStatement
            | Rule::WithStatement
            | Rule::MatchArm
            | Rule::ConstMatchArm
            | Rule::ConstMatchExprArm => {
                if matches!(
                    node.rule,
                    Rule::Procedure
                        | Rule::ConstFunction
                        | Rule::LawDefinition
                        | Rule::ProofDefinition
                ) {
                    self.line(node.start, depth);
                }
                let mut clauses = false;
                for child in &node.kids {
                    if node.rule == Rule::ForStatement && child.rule == Rule::Dot {
                        self.at[child.start + 2].tight_left = true;
                    }
                    if matches!(
                        node.rule,
                        Rule::Procedure
                            | Rule::TraitMethodItem
                            | Rule::LawDefinition
                            | Rule::ProofDefinition
                    ) && child.rule == Rule::Attribute
                    {
                        self.line(child.start, depth);
                        self.line(child.end, depth);
                    }
                    if matches!(
                        child.rule,
                        Rule::ContractClause | Rule::EffectClause | Rule::LoopClause
                    ) && self.breaks_before(child.start)
                    {
                        self.line(child.start, depth + 1);
                        clauses = true;
                    }
                    if matches!(child.rule, Rule::Statements | Rule::ConstBlock) {
                        if std::mem::take(&mut clauses) && self.tokens[child.start].text == "{" {
                            self.boundary(child.start, depth);
                        }
                        self.modern_block(child, depth);
                    } else {
                        self.visit(child, depth);
                    }
                }
            }
            Rule::ConstFunctionParameters => {
                self.at[node.start].tight_left = true;
                self.children(node, depth);
            }
            Rule::ConstCall | Rule::ConstMethodSuffix | Rule::StepBy | Rule::ReverseRange => {
                if let Some(open) = node.kids.iter().find(|n| n.rule == Rule::LeftParenthesis) {
                    self.at[open.start].tight_left = true;
                }
                self.children(node, depth);
            }
            Rule::ConstBlock => {
                for statement in node.kids.iter().filter(|n| n.rule == Rule::ConstStatement) {
                    self.line(statement.start, depth);
                    self.visit(statement, depth);
                }
            }
            Rule::MatchStatement | Rule::ConstMatch | Rule::ConstMatchExpression => {
                let mut arms = false;
                for kid in &node.kids {
                    if matches!(
                        kid.rule,
                        Rule::MatchArm | Rule::ConstMatchArm | Rule::ConstMatchExprArm
                    ) {
                        self.line(kid.start, depth + 1);
                        self.visit(kid, depth + 1);
                        arms = true;
                    } else {
                        self.visit(kid, depth);
                    }
                }
                if arms {
                    self.boundary(node.end - 1, depth);
                } else {
                    self.at[node.end - 1].tight_left = true;
                }
            }
            Rule::RecordPattern | Rule::ModernRecordPattern | Rule::ConstStructPattern => {
                for child in &node.kids {
                    if child.rule == Rule::ExclusiveRange {
                        self.at[child.start].space_left = true;
                    } else {
                        self.visit(child, depth);
                    }
                }
            }
            Rule::ConstRecordUpdate => {
                self.at[node.start].space_left = true;
                self.at[node.start].prefix = true;
                self.children(node, depth);
            }
            Rule::ExclusiveRange | Rule::InclusiveRange => {
                self.at[node.start].prefix = true;
                self.at[node.start].tight_left = true;
            }
            Rule::NeedsClause | Rule::FailsClause => {
                let open = node.start + 1;
                if self.tokens[open].text == "(" {
                    self.at[open].tight_left = true;
                } else {
                    self.at[open].space_left = true;
                }
                self.children(node, depth);
            }
            Rule::ArrayDeclaration | Rule::SliceDeclaration | Rule::TypeAlias => {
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

    fn channel_capacity(&mut self, node: &Cst, depth: usize) {
        self.visit(node, depth);
        for i in node.start + 1..node.end {
            let prev = &self.tokens[i - 1];
            let token = &self.tokens[i];
            if token.text == ">" && prev.text.ends_with('>') && prev.span.end < token.span.start {
                self.at[i].tight_left = false;
            }
        }
    }

    fn item_block(&mut self, node: &Cst, depth: usize) {
        self.line(node.start, depth);
        let mut has_items = false;
        for child in &node.kids {
            match child.rule {
                Rule::Declaration
                | Rule::Procedure
                | Rule::TraitConstItem
                | Rule::TraitMethodItem
                | Rule::TraitConstFnItem => {
                    self.line(child.start, depth + 1);
                    self.visit(child, depth + 1);
                    has_items = true;
                }
                Rule::RightBrace if has_items => self.boundary(child.start, depth),
                Rule::RightBrace => {
                    self.at[child.start].tight_left = true;
                    if node.rule == Rule::RegionDefinition {
                        self.at[child.start].set_leading(depth + 1);
                    }
                }
                _ => self.visit(child, depth),
            }
        }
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
        if node
            .kids
            .iter()
            .any(|k| matches!(k.rule, Rule::Statement | Rule::ConstStatement))
            || self.source[open..close].contains("//")
        {
            self.visit(node, depth + 1);
            self.boundary(node.end - 1, depth);
        } else {
            self.at[node.end - 1].tight_left = true;
        }
    }
}

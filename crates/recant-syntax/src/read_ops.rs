use crate::grammar::Rule;
use recant_ast::ast::Spelled;

pub(crate) fn from_rule<O: Spelled>(rule: Rule) -> Option<O> {
    let text = rule.terminal()?;
    O::ALL.iter().copied().find(|op| op.spelling() == text)
}

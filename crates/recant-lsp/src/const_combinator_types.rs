//! Value types of const call and postfix chains that pass through built-in array combinators.

use crate::analysis::Analysis;
use crate::const_pattern_symbols::ValueType;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

/// One left-to-right step of a const call or postfix chain.
enum Step<'a> {
    Name(usize),
    Base(&'a Cst),
    Field(usize),
    Index,
    Call(usize, Vec<&'a Cst>),
}

/// Flattens the grammar alternatives of a chain into steps. Returns `None` on an unknown shape.
fn steps<'a>(node: &'a Cst, out: &mut Vec<Step<'a>>) -> Option<()> {
    let mut generics = 0;
    let mut kids = node.kids.iter();
    while let Some(kid) = kids.next() {
        match kid.rule {
            Rule::MethodTarget
            | Rule::Place
            | Rule::ConstReceiver
            | Rule::ConstFieldReceiver
            | Rule::ConstFieldStep
            | Rule::ConstIndexStep
            | Rule::ConstPostfixSuffix
            | Rule::ConstMethodSuffix => steps(kid, out)?,
            Rule::Identifier | Rule::QualifiedName | Rule::AssociatedTarget if out.is_empty() => {
                out.push(Step::Name(kid.end - 1));
            }
            Rule::Identifier | Rule::TupleIndex => out.push(Step::Field(kid.start)),
            Rule::Dot | Rule::RightBracket => {}
            Rule::LeftBracket => {
                kids.next()?;
                out.push(Step::Index);
            }
            Rule::ConstArguments => {
                generics = kid
                    .kids
                    .iter()
                    .filter(|n| n.rule == Rule::ConstWord)
                    .count();
            }
            Rule::LeftParenthesis if out.is_empty() => {
                out.push(Step::Base(kids.next()?));
                kids.next()?;
            }
            Rule::LeftParenthesis => {
                let args = kids
                    .by_ref()
                    .take_while(|n| n.rule != Rule::RightParenthesis)
                    .filter(|n| n.rule == Rule::Expression)
                    .collect();
                out.push(Step::Call(generics, args));
                generics = 0;
            }
            _ if out.is_empty() => out.push(Step::Base(kid)),
            _ => return None,
        }
    }
    Some(())
}

/// Skips the single-child precedence levels of an expression, which would spend the depth budget.
fn operand(mut node: &Cst) -> &Cst {
    if node.rule != Rule::Expression {
        return node;
    }
    while let [only] = node.kids.as_slice()
        && (only.start, only.end) == (node.start, node.end)
    {
        let last = matches!(node.rule, Rule::Primary | Rule::ConstAtom);
        node = only;
        if last {
            break;
        }
    }
    node
}

fn pairs<'a>(left: ValueType<'a>, right: ValueType<'a>) -> ValueType<'a> {
    ValueType::Array(Box::new(ValueType::Pair(Box::new(left), Box::new(right))))
}

impl Analysis {
    /// Types a const call or postfix chain. A user-defined method always wins over a combinator.
    pub(crate) fn combinator_type<'a>(
        &'a self,
        file: usize,
        node: &'a Cst,
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let chained = match node.rule {
            Rule::ConstCall => true,
            Rule::Primary | Rule::ConstAtom => {
                node.kids.iter().any(|n| n.rule == Rule::ConstPostfixSuffix)
            }
            _ => false,
        };
        if !chained {
            return None;
        }
        let mut list = Vec::new();
        steps(node, &mut list)?;
        let tokens = &self.graph.files[file].tokens;
        let mut list = list.into_iter().peekable();
        let mut value = match list.next()? {
            Step::Base(base) => self.pattern_source_type(file, operand(base), depth)?,
            Step::Name(at) => {
                list.next_if(|step| matches!(step, Step::Call(..)));
                self.pattern_symbol_type(self.resolve(file, at)?, depth)?
            }
            _ => return None,
        };
        while let Some(step) = list.next() {
            value = match step {
                Step::Index if value.is_array() => value.item(),
                Step::Field(at) => match list.next_if(|step| matches!(step, Step::Call(..))) {
                    Some(Step::Call(generics, args)) => match self.resolve(file, at) {
                        Some(hit) => self.pattern_symbol_type(hit, depth)?,
                        None => {
                            let name = tokens[at].text.as_str();
                            self.combinator(file, name, value, generics, &args, depth)?
                        }
                    },
                    _ => match (value, tokens[at].text.as_str()) {
                        (ValueType::Pair(left, _), "0") => *left,
                        (ValueType::Pair(_, right), "1") => *right,
                        (ValueType::Record(owner), field) => {
                            self.record_field(&owner, field, depth)?
                        }
                        _ => return None,
                    },
                },
                _ => return None,
            };
        }
        Some(value)
    }

    fn combinator<'a>(
        &'a self,
        file: usize,
        name: &str,
        receiver: ValueType<'a>,
        generics: usize,
        args: &[&'a Cst],
        depth: usize,
    ) -> Option<ValueType<'a>> {
        let wanted = match name {
            "chunks" | "windows" | "take" | "skip" | "repeat" => 1,
            "slice" => 2,
            _ => 0,
        };
        if generics != wanted || !receiver.is_array() {
            return None;
        }
        match (name, args) {
            ("enumerate", []) => Some(pairs(ValueType::Scalar("u32"), receiver.item())),
            ("zip", [other]) => {
                let other = self.pattern_source_type(file, operand(other), depth)?;
                other
                    .is_array()
                    .then(|| pairs(receiver.item(), other.item()))
            }
            ("chunks" | "windows", []) => Some(ValueType::Array(Box::new(ValueType::Array(
                Box::new(receiver.item()),
            )))),
            ("flatten", []) if receiver.is_nested_array() => {
                Some(ValueType::Array(Box::new(receiver.item().item())))
            }
            ("transpose", []) if receiver.is_nested_array() => Some(ValueType::Array(Box::new(
                ValueType::Array(Box::new(receiver.item().item())),
            ))),
            ("reverse", []) | ("rotate_left" | "rotate_right", [_]) => Some(receiver),
            ("take" | "skip" | "slice" | "repeat", []) => {
                Some(ValueType::Array(Box::new(receiver.item())))
            }
            ("concat", [other]) => self
                .pattern_source_type(file, operand(other), depth)
                .filter(ValueType::is_array)
                .map(|_| ValueType::Array(Box::new(receiver.item()))),
            _ => None,
        }
    }
}

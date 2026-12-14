use crate::egraph::{EGraph, Id, Node};
use crate::pattern::Pat;
use recant_ast::ast::Spelled;
use recant_mir::ir::{BinOp, ShiftOp};

/// The classes of an e-graph by the operators of their nodes, each list
/// ascending, built in one pass.
#[derive(Clone, Debug, Default)]
pub struct OpIndex {
    all: Vec<Id>,
    bin: [Vec<Id>; BinOp::ALL.len()],
    not: Vec<Id>,
    shift: [Vec<Id>; ShiftOp::ALL.len()],
}

impl OpIndex {
    /// Fill the index from the classes of `g`, reusing its lists.
    pub fn rebuild_from(&mut self, g: &EGraph) {
        for list in self.bin.iter_mut().chain(&mut self.shift) {
            list.clear();
        }
        self.all.clear();
        self.not.clear();
        for a in g.roots() {
            self.all.push(a);
            for n in g.nodes(a) {
                let list = match n {
                    Node::Bin(op, _, _) => &mut self.bin[*op as usize],
                    Node::Not(_) => &mut self.not,
                    Node::Shift(op, _, _) => &mut self.shift[*op as usize],
                    Node::Lit(_) | Node::Val(_) | Node::Wide(..) => continue,
                };
                if list.last() != Some(&a) {
                    list.push(a);
                }
            }
        }
    }

    /// The classes in which `p` can match, ascending: those with a node of
    /// its operator, or every class when its root is not an operator.
    pub fn classes_for(&self, p: &Pat) -> &[Id] {
        match p {
            Pat::Bin(op, _, _) => &self.bin[*op as usize],
            Pat::Not(_) => &self.not,
            Pat::Shift(op, _, _) => &self.shift[*op as usize],
            Pat::Var(_) | Pat::Param(_) | Pat::Lit(_) | Pat::Ctz(_) => &self.all,
        }
    }
}

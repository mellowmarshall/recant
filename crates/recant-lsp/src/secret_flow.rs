use crate::analysis::{Analysis, Resolved};
use crate::symbols::{Class, Symbol};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

const DEPTH: usize = 6;

impl Analysis {
    pub(crate) fn tainted(&self, hit: &Resolved<'_>) -> bool {
        hit.secret || self.flows(hit.file, hit.symbol, DEPTH)
    }

    fn flows(&self, file: usize, symbol: &Symbol, depth: usize) -> bool {
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        let Some(node) = symbol
            .initializer
            .as_ref()
            .filter(|_| symbol.class == Class::Variable)
        else {
            return false;
        };
        match node.rule {
            Rule::ModernPatternAlternative | Rule::MatchPattern => self
                .enum_payload(file, symbol, node)
                .is_some_and(|(_, secret)| secret),
            Rule::Expression => self.reads(file, node, depth),
            _ => false,
        }
    }

    fn reads(&self, file: usize, node: &Cst, depth: usize) -> bool {
        if node.rule == Rule::DeclassifyValue {
            return false;
        }
        if matches!(node.rule, Rule::Place | Rule::ArrayElement)
            && let Some(hit) = node
                .end
                .checked_sub(1)
                .and_then(|at| self.resolve(file, at))
            && (hit.secret || self.flows(hit.file, hit.symbol, depth))
        {
            return true;
        }
        node.kids.iter().any(|kid| self.reads(file, kid, depth))
    }

    pub(crate) fn alias_secret(&self, mut file: usize, mut offset: usize, ty: &str) -> bool {
        let mut ty = ty.to_owned();
        for _ in 0..16 {
            let name = ty.strip_prefix("type ").unwrap_or(&ty);
            let hit = match name.split_once("::") {
                Some((alias, member)) => self
                    .module(file, alias)
                    .and_then(|target| self.exported_in(target, member, &[Class::TypeAlias])),
                None => self.named(file, offset, name, Some(Class::TypeAlias)),
            };
            let Some(hit) = hit else {
                return false;
            };
            if hit.secret {
                return true;
            }
            let Some(next) = hit.symbol.struct_type.clone() else {
                return false;
            };
            file = hit.file;
            offset = hit.symbol.selection.start;
            ty = next;
        }
        false
    }
}

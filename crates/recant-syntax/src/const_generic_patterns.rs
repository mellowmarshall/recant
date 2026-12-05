use crate::const_generic_procs::Scope;
use crate::const_generic_types::{Expansion, Failure};
use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::kids;

impl Expansion {
    pub fn pattern_subject(
        &mut self,
        unit: usize,
        node: &mut Cst,
        scope: &Scope,
    ) -> Result<(), Failure> {
        if !matches!(node.rule, MatchStatement | ModernIfLet | RetagStatement) {
            return Ok(());
        }
        let element = kids(node, ArrayElement).first().copied();
        let place = element
            .and_then(|el| kids(el, Place).first().copied())
            .or_else(|| kids(node, Place).first().copied());
        let Some(place) = place else { return Ok(()) };
        let mut ty = self.place_type(unit, place, scope)?;
        if element.is_some() {
            ty = crate::record_arrays::parts(&ty)
                .map(|(ty, _)| ty.to_owned())
                .unwrap_or(ty);
        }
        ty = self.alias_type(unit, &ty, 0)?;
        let Some((owner, _)) = self.concrete.get(&ty).cloned() else {
            return Ok(());
        };
        for child in &mut node.kids {
            if matches!(child.rule, MatchArm | MatchPattern | VariantTag) {
                self.pattern_owner(unit, child, &owner, &ty)?;
            }
        }
        Ok(())
    }

    fn pattern_owner(
        &mut self,
        unit: usize,
        node: &mut Cst,
        owner: &str,
        ty: &str,
    ) -> Result<(), Failure> {
        if node.rule == Statements {
            return Ok(());
        }
        if node.rule == VariantTag
            && let Some(id) = node.kids.iter_mut().find(|n| n.rule == Identifier)
            && self.name(unit, id)? == owner
        {
            replace(id, &mut self.units[unit].tokens, ty.to_owned(), None);
        }
        for child in &mut node.kids {
            self.pattern_owner(unit, child, owner, ty)?;
        }
        Ok(())
    }
}

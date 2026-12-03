use super::{Act, Stop};
use crate::eval::eval;
use crate::ir::{Expr, Value};

impl Act<'_, '_> {
    /// The value of `e`, which must not read `not` (core.bend's order:
    /// a read of a value that is not live, or of `not`, is `SCheck`; then
    /// a read of a parked value is `SParked`).
    fn word(&self, e: &Expr, not: Option<Value>) -> Result<u32, Stop> {
        let get = |v| (Some(v) != not).then(|| self.env.get(&v)).flatten();
        // one walk of the expression when every value it reads is live
        // and unparked (#282)
        let live = |v| get(v).filter(|c| c.park.is_none()).map(|c| c.w);
        if let Some(w) = eval(e, &live) {
            return Ok(w);
        }
        let mut why = Stop::Assert;
        e.each_value(&mut |v| match get(v) {
            None => why = Stop::Check,
            Some(c) if c.park.is_some() && why != Stop::Check => why = Stop::Parked,
            _ => (),
        });
        Err(why)
    }

    pub(super) fn truth(&self, e: &Expr) -> Result<bool, Stop> {
        Ok(self.word(e, None)? != 0)
    }

    /// The value of `e` for an instruction that consumes `src` (core.bend
    /// `upd_ok` then `rlive`): `SCheck` when `e` reads `src` or a value
    /// that is not live, or `src` is not live; then `SParked` when `src` or
    /// a value `e` reads is parked.
    pub(super) fn word_of(&self, e: &Expr, src: Value) -> Result<u32, Stop> {
        let x = self.env.get(&src).ok_or(Stop::Check)?;
        let operand = self.word(e, Some(src));
        if x.park.is_some() && !matches!(&operand, Err(Stop::Check)) {
            return Err(Stop::Parked);
        }
        operand
    }
}

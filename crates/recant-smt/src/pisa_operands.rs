//! The register operands of each PISA-T instruction, read from the ISA
//! spec itself: `spec/isa/isa.bend`'s `operands` function lists, for each
//! constructor, the fields that name a register (the ones its guard checks
//! exist, `all_exist`). Every other field (`imm`, `sh`, `off`) is a number
//! the instruction uses as it is. So the fact is written once, in the
//! spec; the rule lemmas' renaming check ([`crate::backend_rename`]) reads
//! it here. A spec that cannot be read this way is an error, never a guess.

use crate::pisa_decode::block;

type Table = Vec<(&'static str, Vec<&'static str>)>;

/// The register fields of constructor `name`, in the spec's order.
pub fn operands(name: &str) -> Result<&'static [&'static str], String> {
    static TABLE: recant_meter::Once<Result<Table, String>> = recant_meter::Once::new();
    let t = TABLE
        .get_or_init(read)
        .as_ref()
        .map_err(|e| format!("spec/isa/isa.bend `operands`: {e}"))?;
    t.iter()
        .find(|(n, _)| *n == name)
        .map(|(_, f)| f.as_slice())
        .ok_or_else(|| format!("spec/isa/isa.bend `operands` has no case `{name}`"))
}

/// Each `case C{fields}:` of `operands` and the `RCons` fields of its body.
fn read() -> Result<Table, String> {
    let mut out = Vec::new();
    let mut lines = block("operands").map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("match i:") {
        return Err("not one `match i:`".into());
    }
    while let Some(l) = lines.next() {
        let head = l
            .strip_prefix("case ")
            .and_then(|h| h.strip_suffix(':'))
            .ok_or_else(|| format!("`{l}` is not a case"))?;
        let (name, pat) = head
            .split_once('{')
            .ok_or_else(|| format!("`{l}`: no fields"))?;
        let fields: Vec<&str> = pat
            .trim_end_matches('}')
            .split(',')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .collect();
        let body = lines.next().ok_or_else(|| format!("`{l}`: no body"))?;
        let regs: Vec<&'static str> = body
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty() && *w != "RCons" && *w != "RNil")
            .collect();
        if let Some(r) = regs.iter().find(|r| !fields.contains(r)) {
            return Err(format!("`{name}`: `{r}` is not one of its fields"));
        }
        out.push((name, regs));
    }
    match out.is_empty() {
        true => Err("no cases".into()),
        false => Ok(out),
    }
}

#[cfg(test)]
mod tests {
    use super::operands;

    #[test]
    fn the_spec_names_each_instructions_registers() {
        assert_eq!(operands("IAndx"), Ok(&["d", "a", "b"][..]));
        assert_eq!(operands("ISllx"), Ok(&["d", "a"][..]));
        assert_eq!(operands("IXori"), Ok(&["d"][..]));
        assert_eq!(operands("ICbnz"), Ok(&["s"][..]));
        assert_eq!(operands("IHalt"), Ok(&[][..]));
        assert!(operands("INope").is_err());
    }
}

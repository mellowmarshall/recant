//! A reader of a claim's text as its clauses, for the tests that check a
//! certificate's parts against its claim (`backend_split`, `two64_whole`):
//! written apart from `recant_smt::cert_split`'s own reader, so a part
//! dropped or changed there is not hidden by the same code here.

/// A formula of the claim's text: an atom or a list, each as its text.
pub enum Sx<'a> {
    Atom(&'a str),
    List(&'a str, Vec<Sx<'a>>),
}

/// The formula of `s` (one item) and the rest of the text after it.
pub fn read(s: &str) -> (Sx<'_>, &str) {
    let s = s.trim_start();
    if let Some(mut rest) = s.strip_prefix('(') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix(')') {
                let text = &s[..s.len() - after.len()];
                return (Sx::List(text, items), after);
            }
            let (x, after) = read(rest);
            items.push(x);
            rest = after;
        }
    }
    let end = s
        .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .unwrap_or(s.len());
    (Sx::Atom(&s[..end]), &s[end..])
}

/// The text of a formula.
pub fn text<'a>(x: &Sx<'a>) -> &'a str {
    match x {
        Sx::Atom(a) | Sx::List(a, _) => a,
    }
}

/// The clauses of `x` under the antecedents `ants`: each a conjunct and the
/// sorted set of its antecedents, added to `out`.
pub fn clauses<'a>(x: &Sx<'a>, ants: &[&'a str], out: &mut Vec<(Vec<&'a str>, &'a str)>) {
    if let Sx::List(_, items) = x
        && let Some(Sx::Atom(op)) = items.first()
    {
        match *op {
            "and" => {
                for c in &items[1..] {
                    clauses(c, ants, out);
                }
                return;
            }
            "=>" if items.len() >= 3 => {
                let mut more = ants.to_vec();
                more.extend(items[1..items.len() - 1].iter().map(text));
                clauses(&items[items.len() - 1], &more, out);
                return;
            }
            _ => {}
        }
    }
    let mut set = ants.to_vec();
    set.sort_unstable();
    set.dedup();
    out.push((set, text(x)));
}

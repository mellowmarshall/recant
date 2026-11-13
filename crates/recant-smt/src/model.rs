//! Reading what the solver prints: the `sat`/`unsat`/`unknown` answers
//! of `(check-sat)` and the `((name value) ...)` lists of `(get-value)`.

/// A value of a `(get-value)` answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Val {
    /// A Boolean.
    Bool(bool),
    /// A bit-vector, as a number: up to 128 bits (the division plan's
    /// words, #498, #500); a wider value is an error, never a value.
    Bv(u128),
}

/// One response of the solver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    /// The answer of a `(check-sat)`: `sat`, `unsat`, `unknown`, `timeout`.
    Status(String),
    /// The answer of a `(get-value)`: each name with its value.
    Values(Vec<(String, Val)>),
}

/// An s-expression.
#[derive(Clone, Debug)]
enum Sx {
    Atom(String),
    List(Vec<Sx>),
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        match ch {
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(ch.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn sexprs(text: &str) -> Result<Vec<Sx>, String> {
    let mut stack: Vec<Vec<Sx>> = vec![Vec::new()];
    for t in tokens(text) {
        match t.as_str() {
            "(" => stack.push(Vec::new()),
            ")" => {
                let done = stack.pop().ok_or("unbalanced `)`")?;
                stack
                    .last_mut()
                    .ok_or("unbalanced `)`")?
                    .push(Sx::List(done));
            }
            _ => stack.last_mut().ok_or("unbalanced")?.push(Sx::Atom(t)),
        }
    }
    match (stack.pop(), stack.is_empty()) {
        (Some(top), true) => Ok(top),
        _ => Err("unbalanced `(`".to_string()),
    }
}

fn value(x: &Sx) -> Result<Val, String> {
    let num = |digits: &str, radix: u32| {
        u128::from_str_radix(digits, radix).map_err(|e| format!("{digits}: {e}"))
    };
    match x {
        Sx::Atom(a) if a == "true" => Ok(Val::Bool(true)),
        Sx::Atom(a) if a == "false" => Ok(Val::Bool(false)),
        Sx::Atom(a) => match (a.strip_prefix("#x"), a.strip_prefix("#b")) {
            (Some(h), _) => num(h, 16).map(Val::Bv),
            (_, Some(b)) => num(b, 2).map(Val::Bv),
            // a numeral: a word of the integer reading (`crate::llvm_int`)
            _ => num(a, 10).map(Val::Bv),
        },
        // (_ bvN w)
        Sx::List(l) => match l.as_slice() {
            [Sx::Atom(u), Sx::Atom(n), Sx::Atom(_)] if u == "_" => n
                .strip_prefix("bv")
                .ok_or_else(|| format!("not a value: {n}"))
                .and_then(|d| num(d, 10))
                .map(Val::Bv),
            _ => Err(format!("not a value: {x:?}")),
        },
    }
}

/// Every response in `text`, in order.
pub fn responses(text: &str) -> Result<Vec<Response>, String> {
    sexprs(text)?
        .iter()
        .map(|x| match x {
            Sx::Atom(a) => Ok(Response::Status(a.clone())),
            Sx::List(pairs) => pairs
                .iter()
                .map(|p| match p {
                    Sx::List(kv) if kv.len() == 2 => match &kv[0] {
                        Sx::Atom(k) => Ok((k.clone(), value(&kv[1])?)),
                        k => Err(format!("not a name: {k:?}")),
                    },
                    _ => Err(format!("not a (name value) pair: {p:?}")),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Response::Values),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Response, Val, responses};

    /// A 128-bit value of the division plan (#500) is read in each of the
    /// solver's forms; a wider one is an error, never a value.
    #[test]
    fn values_up_to_128_bits_are_read() {
        let top = 1u128 << 127 | 5;
        let hex = format!("#x{top:032x}");
        let bin = format!("#b{top:0128b}");
        let text = format!("sat\n((k {hex}) (v {bin}) (q (_ bv{top} 128)))\n");
        let want = ["k", "v", "q"].map(|n| (n.to_string(), Val::Bv(top)));
        assert_eq!(
            responses(&text),
            Ok(vec![
                Response::Status("sat".into()),
                Response::Values(want.to_vec())
            ])
        );
        let wide = format!("((k #x1{top:032x}))");
        assert!(responses(&wide).is_err(), "a 132-bit value is read");
    }
}

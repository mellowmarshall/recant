use super::tools::with;
use super::{Reply, State};
use recant_syntax::render::string;
use std::collections::BTreeMap;

#[doc = "The session's named bookmarks: whole saved states by name, in name order."]
pub(super) type Marks = BTreeMap<String, State>;

#[doc = "The one argument of `:verb`, or the error that says what it `needs` or `takes`."]
fn one<'a>(verb: &str, rest: &'a str, needs: &str, takes: &str) -> Result<&'a str, String> {
    let mut args = rest.split_whitespace();
    let first = args
        .next()
        .ok_or_else(|| format!(":{verb} needs {needs}"))?;
    match args.next() {
        None => Ok(first),
        Some(_) => Err(format!(":{verb} takes {takes}")),
    }
}

fn valid(name: &str) -> Result<&str, String> {
    let mut chars = name.chars();
    let first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Ok(name);
    }
    Err(format!(
        "invalid mark name `{name}`: start with a letter or _, then use letters, digits, _, or -"
    ))
}

#[doc = "The state saved as `name`, the text after the `@` of a `@NAME` target."]
pub(super) fn lookup<'a>(marks: &'a Marks, name: &str) -> Result<&'a State, String> {
    if name.is_empty() {
        return Err("empty mark name after '@'".into());
    }
    marks.get(name).ok_or_else(|| format!("no mark `{name}`"))
}

#[doc = "`:mark NAME`: save `now` as `NAME`, replacing an earlier mark of that name."]
pub(super) fn mark(marks: &mut Marks, now: &State, rest: &str) -> Result<Reply, String> {
    let name = valid(one("mark", rest, "a name", "one name")?)?;
    let items = now.defs.entries.len();
    let replaced = marks.insert(name.to_owned(), now.clone()).is_some();
    with(
        format!("marked {name} ({items} items)\n"),
        format!(
            ",\"mark\":{},\"replaced\":{replaced},\"items\":{items}",
            string(name)
        ),
    )
}

#[doc = "`:marks`: every mark by name with its definition and `:run` counts."]
pub(super) fn list(marks: &Marks) -> Result<Reply, String> {
    let rows = marks
        .iter()
        .map(|(name, s)| (name, s.defs.entries.len(), s.runs.len()));
    let text: String = rows
        .clone()
        .map(|(name, items, runs)| format!("{name}  ({items} items, {runs} runs)\n"))
        .collect();
    let json: Vec<String> = rows
        .map(|(name, items, runs)| {
            format!(
                "{{\"name\":{},\"items\":{items},\"runs\":{runs}}}",
                string(name)
            )
        })
        .collect();
    with(
        match text.is_empty() {
            true => "no marks\n".into(),
            false => text,
        },
        format!(",\"marks\":[{}]", json.join(",")),
    )
}

#[doc = "`:unmark NAME`: forget one mark."]
pub(super) fn unmark(marks: &mut Marks, rest: &str) -> Result<Reply, String> {
    let name = one("unmark", rest, "a name", "one name")?;
    marks
        .remove(name)
        .ok_or_else(|| format!("no mark `{name}`"))?;
    with(
        format!("unmarked {name}\n"),
        format!(",\"mark\":{}", string(name)),
    )
}

#[doc = "`:clear marks|m | history|h | all`: forget every mark, the `:run` history, or both; the definitions, the store, `:undo` and `:redo` are not changed."]
pub(super) fn clear(
    marks: &mut Marks,
    runs: &mut Vec<Option<String>>,
    rest: &str,
) -> Result<Reply, String> {
    let (target, both) = match rest {
        "marks" | "m" => ("marks", (true, false)),
        "history" | "h" => ("history", (false, true)),
        "all" => ("all", (true, true)),
        _ => return Err(":clear expects marks|m, history|h or all".into()),
    };
    let m = if both.0 {
        std::mem::take(marks).len()
    } else {
        0
    };
    let r = if both.1 {
        std::mem::take(runs).len()
    } else {
        0
    };
    let count = |n: usize, noun: &str| format!("{n} {noun}{}", if n == 1 { "" } else { "s" });
    let cleared = match both {
        (true, true) => format!("{}, {}", count(m, "mark"), count(r, "run")),
        (true, false) => count(m, "mark"),
        _ => count(r, "run"),
    };
    with(
        format!("cleared {cleared}\n"),
        format!(",\"target\":\"{target}\",\"marks\":{m},\"runs\":{r}"),
    )
}

#[doc = "The name and a copy of the state that the `@NAME` argument of `:restore` names."]
pub(super) fn restore(marks: &Marks, rest: &str) -> Result<(String, State), String> {
    let hint = ": :restore @NAME";
    let arg = one(
        "restore",
        rest,
        &format!("a mark{hint}"),
        &format!("one mark{hint}"),
    )?;
    let name = arg
        .strip_prefix('@')
        .ok_or_else(|| format!(":restore expects `@NAME`, not `{arg}`"))?;
    Ok((name.to_owned(), lookup(marks, name)?.clone()))
}

#[doc = "The reply of a `:restore` that brought `items` definitions back from `name`."]
pub(super) fn restored(name: &str, items: usize) -> Result<Reply, String> {
    with(
        format!("restored @{name} ({items} items)\n"),
        format!(",\"mark\":{},\"items\":{items}", string(name)),
    )
}

#[derive(Clone, Copy)]
pub(super) enum Nav {
    Step,
    Back,
    Next,
    Rnext,
    Finish,
    Rfinish,
    Continue,
    Rcontinue,
    Burn,
    Rburn,
    Park,
    Rpark,
}

#[derive(Clone, Copy)]
pub(super) enum Format {
    Hex,
    Unsigned,
    Signed,
}

pub(super) enum Command {
    Eval(String),
    ToggleBreak(u64, bool),
    ToggleWatch(String, bool),
    PrintAs(Format, String),
    Move(Nav, u64),
    Goto(usize),
    Until(bool, String),
    Break(String, Option<String>),
    Breaks,
    Delete(u64),
    Watch(String, Option<String>),
    Watches,
    Unwatch(String),
    Print(Option<String>),
    State(Option<String>),
    Mem(usize, Option<usize>),
    Burns,
    Parks,
    History(Option<String>),
    Diff(usize, Option<usize>),
    Stats,
    Backtrace,
    List(usize),
    Status,
    Help,
    Quit,
}

fn number(s: &str) -> Result<u64, String> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err(format!("expected an unsigned integer, got `{s}`"));
    }
    s.parse().map_err(|_| format!("integer out of range: {s}"))
}

pub(super) fn index(s: &str) -> Result<usize, String> {
    usize::try_from(number(s)?).map_err(|_| "integer out of range".into())
}

pub(super) fn parse(text: &str) -> Result<Command, String> {
    let args: Vec<_> = text.split_whitespace().collect();
    let Some(verb) = args.first() else {
        return Err("empty command".into());
    };
    let verb = verb.to_ascii_lowercase();
    let rest = &args[1..];
    let none = || {
        if rest.is_empty() {
            Ok(())
        } else {
            Err("too many arguments".to_string())
        }
    };
    let one = || match rest {
        [arg] => Ok(*arg),
        _ => Err("expected one argument".to_string()),
    };
    let count = || match rest {
        [] => Ok(1),
        [arg] => number(arg).and_then(|n| {
            if n > 0 {
                Ok(n)
            } else {
                Err("count must be positive".into())
            }
        }),
        _ => Err("expected at most one count".into()),
    };
    let nav = match verb.as_str() {
        "step" | "s" => Some(Nav::Step),
        "back" | "b" => Some(Nav::Back),
        "next" | "n" => Some(Nav::Next),
        "rnext" | "rn" => Some(Nav::Rnext),
        "continue" | "c" => {
            none()?;
            Some(Nav::Continue)
        }
        "rcontinue" | "rc" => {
            none()?;
            Some(Nav::Rcontinue)
        }
        "finish" => {
            none()?;
            Some(Nav::Finish)
        }
        "rfinish" => {
            none()?;
            Some(Nav::Rfinish)
        }
        "burn" | "rburn" | "park" | "rpark" => {
            none()?;
            Some(match verb.as_str() {
                "burn" => Nav::Burn,
                "rburn" => Nav::Rburn,
                "park" => Nav::Park,
                _ => Nav::Rpark,
            })
        }
        _ => None,
    };
    if let Some(nav) = nav {
        return Ok(Command::Move(nav, count()?));
    }
    Ok(match verb.as_str() {
        "goto" => Command::Goto(index(one()?)?),
        "restart" => {
            none()?;
            Command::Goto(0)
        }
        "break" => match rest {
            [target] => Command::Break((*target).into(), None),
            [target, "if", cond @ ..] if !cond.is_empty() => {
                Command::Break((*target).into(), Some(cond.join(" ")))
            }
            _ => return Err("expected break LINE|PROC [if LHS OP RHS]".into()),
        },
        "delete" => Command::Delete(number(one()?)?),
        "until" | "runtil" => {
            if rest.is_empty() {
                return Err(format!("expected {verb} LHS OP RHS"));
            }
            Command::Until(verb == "until", rest.join(" "))
        }
        "watch" => match rest {
            [target] => Command::Watch((*target).into(), None),
            [target, "if", cond @ ..] if !cond.is_empty() => {
                Command::Watch((*target).into(), Some(cond.join(" ")))
            }
            _ => return Err("expected watch TARGET [if LHS OP RHS]".into()),
        },
        "unwatch" => Command::Unwatch(one()?.into()),
        "eval" => {
            if rest.is_empty() {
                return Err("expected eval COND".into());
            }
            Command::Eval(rest.join(" "))
        }
        "disable" | "enable" => match rest {
            ["break" | "b", id] => Command::ToggleBreak(number(id)?, verb == "enable"),
            ["watch" | "w", target] => Command::ToggleWatch((*target).into(), verb == "enable"),
            _ => return Err(format!("expected {verb} break|b ID | watch|w TARGET")),
        },
        v if v.starts_with("p/") || v.starts_with("print/") => {
            let format = match v.split_once('/') {
                Some((_, "x")) => Format::Hex,
                Some((_, "u")) => Format::Unsigned,
                Some((_, "d")) => Format::Signed,
                _ => return Err(format!("unknown print format in `{v}`: use /x, /u, or /d")),
            };
            match rest {
                [] => return Err(format!("format requires a target: {v} TARGET")),
                [target] => Command::PrintAs(format, (*target).into()),
                _ => return Err("expected one target".into()),
            }
        }
        "print" | "p" => Command::Print(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one variable".into()),
        }),
        "state" => Command::State(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one path".into()),
        }),
        "mem" => match rest {
            [] => Command::Mem(0, None),
            [a] => Command::Mem(index(a)?, None),
            [a, n] => Command::Mem(index(a)?, Some(index(n)?)),
            _ => return Err("expected mem [ADDR [LEN]]".into()),
        },
        "history" | "hist" => Command::History(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one target".into()),
        }),
        "diff" => match rest {
            [a] => Command::Diff(index(a)?, None),
            [a, b] => Command::Diff(index(a)?, Some(index(b)?)),
            _ => return Err("expected diff STEP_A [STEP_B]".into()),
        },
        "list" | "l" | "where" => Command::List(match rest {
            [] => 3,
            [n] => index(n)?,
            _ => return Err("expected at most one radius".into()),
        }),
        other => {
            none()?;
            match other {
                "breaks" => Command::Breaks,
                "watches" => Command::Watches,
                "burns" => Command::Burns,
                "parks" => Command::Parks,
                "stats" => Command::Stats,
                "bt" | "backtrace" => Command::Backtrace,
                "status" | "info" => Command::Status,
                "help" | "?" => Command::Help,
                "quit" | "q" => Command::Quit,
                _ => return Err(format!("unknown debugger command `{other}`")),
            }
        }
    })
}

pub(super) fn repeats(c: &Command) -> bool {
    matches!(
        c,
        Command::Until(..)
            | Command::Move(
                Nav::Step
                    | Nav::Back
                    | Nav::Next
                    | Nav::Rnext
                    | Nav::Continue
                    | Nav::Rcontinue
                    | Nav::Burn
                    | Nav::Rburn
                    | Nav::Park
                    | Nav::Rpark,
                _
            )
    )
}

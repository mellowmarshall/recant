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
    Io,
    Rio,
    Branch,
    Rbranch,
    Call,
    Rcall,
    Memory,
    Rmemory,
    Swap,
    Rswap,
    Update,
    Rupdate,
    Horizon,
    Rhorizon,
}

#[derive(Clone, Copy)]
pub(super) enum Format {
    Hex,
    Unsigned,
    Signed,
    Binary,
}

impl Format {
    pub fn spec(self) -> char {
        match self {
            Format::Hex => 'x',
            Format::Unsigned => 'u',
            Format::Signed => 'd',
            Format::Binary => 'b',
        }
    }

    fn parse(kind: &str, verb: &str) -> Result<Self, String> {
        match verb.split_once('/') {
            Some((_, "x")) => Ok(Format::Hex),
            Some((_, "u")) => Ok(Format::Unsigned),
            Some((_, "d")) => Ok(Format::Signed),
            Some((_, "b")) => Ok(Format::Binary),
            _ => Err(format!(
                "unknown {kind} format in `{verb}`: use /x, /u, /d, or /b"
            )),
        }
    }
}

pub(super) enum StepRef {
    Step(usize),
    Mark(String),
    Prev,
    Now,
}

#[derive(Clone, Copy)]
pub(super) enum ClearTarget {
    Breaks,
    Watches,
    Displays,
    Marks,
    All,
}

impl ClearTarget {
    fn parse(rest: &[&str]) -> Option<Self> {
        let [target] = rest else {
            return None;
        };
        Some(match target.to_ascii_lowercase().as_str() {
            "breaks" | "b" => Self::Breaks,
            "watches" | "w" => Self::Watches,
            "displays" | "d" => Self::Displays,
            "marks" | "m" => Self::Marks,
            "all" => Self::All,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum ToggleTarget {
    Breaks,
    Watches,
    Displays,
    All,
}

impl ToggleTarget {
    fn parse(arg: &str) -> Option<Self> {
        Some(match arg.to_ascii_lowercase().as_str() {
            "breaks" => Self::Breaks,
            "watches" => Self::Watches,
            "displays" => Self::Displays,
            "all" => Self::All,
            _ => return None,
        })
    }
}

pub(super) enum Command {
    Clear(ClearTarget),
    ToggleAll(ToggleTarget, bool),
    Calls(Option<String>),
    Branches(Option<String>),
    Updates(Option<String>),
    Horizons(Option<String>),
    Eval(String),
    ToggleBreak(u64, bool),
    ToggleWatch(String, bool),
    PrintAs(Format, String),
    Display(Option<Format>, String),
    Displays,
    Undisplay(u64),
    ToggleDisplay(u64, bool),
    Move(Nav, u64),
    Goto(StepRef),
    Mark(String),
    Marks,
    Unmark(String),
    Until(bool, String),
    Break(String, Option<String>),
    Breaks,
    Delete(u64),
    Watch(String, Option<String>),
    Watches,
    Unwatch(String),
    Print(Option<String>),
    State(Option<String>),
    Mem(Option<Format>, usize, Option<usize>),
    Procs,
    Burns,
    Parks,
    Ios,
    Mems,
    Swaps,
    Flags(Option<String>),
    History(Option<String>),
    Diff(StepRef, Option<StepRef>),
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

fn step_ref(s: &str) -> Result<StepRef, String> {
    if s.eq_ignore_ascii_case("prev") {
        return Ok(StepRef::Prev);
    }
    if s.eq_ignore_ascii_case("init") {
        return Ok(StepRef::Step(0));
    }
    if s.eq_ignore_ascii_case("now") {
        return Ok(StepRef::Now);
    }
    match s.strip_prefix('@') {
        Some("") => Err("empty mark name after '@'".into()),
        Some(name) => Ok(StepRef::Mark(name.into())),
        None => index(s).map(StepRef::Step),
    }
}

fn mark_name(s: &str) -> Result<String, String> {
    let mut chars = s.chars();
    let head = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if head && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        Ok(s.into())
    } else {
        Err(format!(
            "invalid mark name `{s}`: start with a letter or _, then use letters, digits, _, or -"
        ))
    }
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
        "burn" | "rburn" | "park" | "rpark" | "io" | "rio" | "branch" | "rbranch" | "call"
        | "rcall" | "memory" | "rmemory" | "swap" | "rswap" | "update" | "rupdate" | "horizon"
        | "rhorizon" => {
            none()?;
            Some(match verb.as_str() {
                "burn" => Nav::Burn,
                "rburn" => Nav::Rburn,
                "park" => Nav::Park,
                "rpark" => Nav::Rpark,
                "io" => Nav::Io,
                "rio" => Nav::Rio,
                "branch" => Nav::Branch,
                "rbranch" => Nav::Rbranch,
                "call" => Nav::Call,
                "rcall" => Nav::Rcall,
                "memory" => Nav::Memory,
                "rmemory" => Nav::Rmemory,
                "swap" => Nav::Swap,
                "rswap" => Nav::Rswap,
                "update" => Nav::Update,
                "rupdate" => Nav::Rupdate,
                "horizon" => Nav::Horizon,
                _ => Nav::Rhorizon,
            })
        }
        _ => None,
    };
    if let Some(nav) = nav {
        return Ok(Command::Move(nav, count()?));
    }
    Ok(match verb.as_str() {
        "goto" => Command::Goto(step_ref(one()?)?),
        "restart" => {
            none()?;
            Command::Goto(StepRef::Step(0))
        }
        "mark" => match rest {
            [name] => Command::Mark(mark_name(name)?),
            _ => return Err("expected mark NAME".into()),
        },
        "unmark" => match rest {
            [name] => Command::Unmark((*name).into()),
            _ => return Err("expected unmark NAME".into()),
        },
        "break" => match rest {
            [target] => Command::Break((*target).into(), None),
            [target, kw, cond @ ..] if kw.eq_ignore_ascii_case("if") && !cond.is_empty() => {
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
            [target, kw, cond @ ..] if kw.eq_ignore_ascii_case("if") && !cond.is_empty() => {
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
        "disable" | "enable" => {
            let on = verb == "enable";
            if let [target] = rest
                && let Some(target) = ToggleTarget::parse(target)
            {
                return Ok(Command::ToggleAll(target, on));
            }
            let kind = match rest {
                [kind, _] => kind.to_ascii_lowercase(),
                _ => String::new(),
            };
            match (kind.as_str(), rest) {
                ("break" | "b", [_, id]) => Command::ToggleBreak(number(id)?, on),
                ("watch" | "w", [_, target]) => Command::ToggleWatch((*target).into(), on),
                ("display" | "d", [_, id]) => Command::ToggleDisplay(number(id)?, on),
                _ => {
                    return Err(format!(
                        "expected {verb} break|b ID | watch|w TARGET | display|d ID"
                    ));
                }
            }
        }
        "display" => match rest {
            [] => return Err("expected display TARGET".into()),
            [target] => Command::Display(None, (*target).into()),
            _ => return Err("expected one target".into()),
        },
        v if v.starts_with("display/") => {
            let format = Format::parse("display", v)?;
            match rest {
                [] => return Err(format!("format requires a target: {v} TARGET")),
                [target] => Command::Display(Some(format), (*target).into()),
                _ => return Err("expected one target".into()),
            }
        }
        "undisplay" => Command::Undisplay(number(one()?)?),
        v if v.starts_with("p/") || v.starts_with("print/") || v.starts_with("state/") => {
            let kind = if v.starts_with("state/") {
                "state"
            } else {
                "print"
            };
            let format = Format::parse(kind, v)?;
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
        v if v == "mem" || v.starts_with("mem/") => {
            let format = match v {
                "mem" => None,
                _ => Some(Format::parse("mem", v)?),
            };
            match rest {
                [] => Command::Mem(format, 0, None),
                [a] => Command::Mem(format, index(a)?, None),
                [a, n] => Command::Mem(format, index(a)?, Some(index(n)?)),
                _ => return Err(format!("expected {v} [ADDR [LEN]]")),
            }
        }
        "history" | "hist" => Command::History(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one target".into()),
        }),
        "flags" => Command::Flags(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one target".into()),
        }),
        "clear" => Command::Clear(
            ClearTarget::parse(rest)
                .ok_or("expected clear breaks|b | watches|w | displays|d | marks|m | all")?,
        ),
        "calls" => Command::Calls(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one procedure".into()),
        }),
        "branches" => Command::Branches(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one procedure".into()),
        }),
        "updates" => Command::Updates(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one procedure".into()),
        }),
        "horizons" => Command::Horizons(match rest {
            [] => None,
            [arg] => Some((*arg).into()),
            _ => return Err("expected at most one procedure".into()),
        }),
        "diff" => match rest {
            [a] => Command::Diff(step_ref(a)?, None),
            [a, b] => Command::Diff(step_ref(a)?, Some(step_ref(b)?)),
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
                "displays" => Command::Displays,
                "marks" => Command::Marks,
                "procs" | "procedures" => Command::Procs,
                "burns" => Command::Burns,
                "parks" => Command::Parks,
                "ios" => Command::Ios,
                "mems" => Command::Mems,
                "swaps" => Command::Swaps,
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
                    | Nav::Rpark
                    | Nav::Io
                    | Nav::Rio
                    | Nav::Branch
                    | Nav::Rbranch
                    | Nav::Call
                    | Nav::Rcall
                    | Nav::Memory
                    | Nav::Rmemory
                    | Nav::Swap
                    | Nav::Rswap
                    | Nav::Update
                    | Nav::Rupdate
                    | Nav::Horizon
                    | Nav::Rhorizon,
                _
            )
    )
}

#![doc = "Parsed command and navigation types for `recant debug`."]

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
    In,
    Rin,
    Out,
    Rout,
    Return,
    Rreturn,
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

    pub(super) fn parse(kind: &str, verb: &str) -> Result<Self, String> {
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
    pub(super) fn parse(rest: &[&str]) -> Option<Self> {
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
    pub(super) fn parse(arg: &str) -> Option<Self> {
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
    Ins(Option<String>),
    Outs(Option<String>),
    Returns(Option<String>),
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

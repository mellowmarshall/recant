#![doc = "Verb handlers and argument decoders for `recant debug --rpc`."]

use super::{
    cmd_types::{Nav, StepRef},
    cond,
    engine::Session,
    path,
    render::View,
    rpc_json::{audit_json, breakpoints_json, watches_json},
    watch,
};
use crate::bench::baseline_json::Json;
use recant_syntax::render::string;

pub(super) struct RpcState {
    pub(super) direction: &'static str,
}

pub(super) struct Outcome {
    pub(super) diff_range: (usize, usize),
    pub(super) stopped_reason: String,
    pub(super) extra: Option<String>,
    pub(super) quit: bool,
}

pub(super) fn default_diff_range(s: &Session) -> (usize, usize) {
    (s.prev_cursor.unwrap_or(s.cursor), s.cursor)
}

fn param<'a>(params: &'a Json, req: &'a Json, key: &str) -> Option<&'a Json> {
    params.get(key).or_else(|| req.get(key))
}

fn parse_count(params: &Json, req: &Json) -> Result<u64, String> {
    match param(params, req, "count") {
        None | Some(Json::Null) => Ok(1),
        Some(v) => v
            .u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| "count must be a positive integer".into()),
    }
}

fn parse_step_ref(v: &Json) -> Result<StepRef, String> {
    if let Some(n) = v.u64() {
        return usize::try_from(n)
            .map(StepRef::Step)
            .map_err(|_| "step out of range".into());
    }
    if let Some(s) = v.str() {
        if s.eq_ignore_ascii_case("init") {
            return Ok(StepRef::Step(0));
        }
        if s.eq_ignore_ascii_case("prev") {
            return Ok(StepRef::Prev);
        }
        if s.eq_ignore_ascii_case("now") {
            return Ok(StepRef::Now);
        }
        if let Some(mark) = s.strip_prefix('@')
            && !mark.is_empty()
        {
            return Ok(StepRef::Mark(mark.into()));
        }
    }
    Err("expected a non-negative step integer or `init`/`prev`/`now`".into())
}

fn move_reason(s: &Session, forward: bool, default_reason: &str) -> String {
    if let Some(hit) = &s.hit {
        return hit.clone();
    }
    if s.stopped() {
        if let Err(stop) = &s.report.result {
            return format!("stop:{}", stop.name());
        }
        return "stopped".into();
    }
    if !forward && s.cursor == 0 {
        return "entry".into();
    }
    if forward && s.cursor == s.report.events.len() {
        return if s.report.truncated {
            "truncated".into()
        } else {
            "completed".into()
        };
    }
    default_reason.into()
}

fn parse_condition(
    params: &Json,
    req: &Json,
    s: &Session,
    view: &View<'_>,
) -> Result<Option<cond::Condition>, String> {
    let cond_str = param(params, req, "condition")
        .or_else(|| param(params, req, "cond"))
        .map(|v| {
            v.str()
                .ok_or_else(|| "`condition` must be a string".to_string())
        })
        .transpose()?;
    cond_str.map(|c| cond::parse(c, s, view.host)).transpose()
}

fn handle_breakpoint_set(
    params: &Json,
    req: &Json,
    s: &mut Session,
    view: &View<'_>,
) -> Result<Outcome, String> {
    let target = if let Some(line) = param(params, req, "line") {
        line.u64()
            .ok_or_else(|| "`line` must be a positive integer".to_string())?
            .to_string()
    } else if let Some(proc) = param(params, req, "proc") {
        proc.str()
            .ok_or_else(|| "`proc` must be a string".to_string())?
            .to_owned()
    } else if let Some(t) = param(params, req, "target") {
        match t {
            Json::Str(name) => name.clone(),
            _ => t
                .u64()
                .ok_or_else(|| "`target` must be a line number or procedure name".to_string())?
                .to_string(),
        }
    } else {
        return Err("`breakpoint_set` requires `line`, `proc`, or `target`".into());
    };
    let parsed_cond = parse_condition(params, req, s, view)?;
    let bp_id = s.add_break(
        &target,
        parsed_cond,
        &view.locations,
        view.source.lines().count(),
    )?;
    let desc = s.breaks[&bp_id].describe();
    let extra = format!(
        "\"breakpoint\":{{\"id\":{bp_id},\"target\":{},\"description\":{},\"enabled\":true}},\"breakpoints\":{}",
        string(&target),
        string(&desc),
        breakpoints_json(s),
    );
    Ok(Outcome {
        diff_range: default_diff_range(s),
        stopped_reason: s.phase().into(),
        extra: Some(extra),
        quit: false,
    })
}

fn parse_bool_flag(params: &Json, req: &Json, key: &str) -> Result<bool, String> {
    match param(params, req, key) {
        None | Some(Json::Null) => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("`{key}` must be a boolean")),
    }
}

fn handle_breakpoint_clear(params: &Json, req: &Json, s: &mut Session) -> Result<Outcome, String> {
    let clear_all = parse_bool_flag(params, req, "all")?;
    let cleared = if clear_all {
        std::mem::take(&mut s.breaks).len()
    } else {
        let id_val = param(params, req, "breakpoint_id")
            .or_else(|| param(params, req, "bp_id"))
            .or_else(|| {
                if !std::ptr::eq(params, req) {
                    params.get("id")
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                "`breakpoint_clear` requires `breakpoint_id` (or `all: true`)".to_string()
            })?;
        let bp_id = id_val
            .u64()
            .ok_or_else(|| "`breakpoint_id` must be an unsigned integer".to_string())?;
        s.breaks
            .remove(&bp_id)
            .ok_or_else(|| format!("unknown breakpoint {bp_id}"))?;
        1
    };
    let extra = format!(
        "\"cleared\":{cleared},\"breakpoints\":{}",
        breakpoints_json(s),
    );
    Ok(Outcome {
        diff_range: default_diff_range(s),
        stopped_reason: s.phase().into(),
        extra: Some(extra),
        quit: false,
    })
}

fn handle_watch(
    method: &str,
    params: &Json,
    req: &Json,
    s: &mut Session,
    view: &View<'_>,
) -> Result<Outcome, String> {
    let default_action = match method {
        "unwatch" | "watch_clear" => "clear",
        "watches" => "list",
        _ if param(params, req, "target").is_some() => "set",
        _ => "list",
    };
    let action = match param(params, req, "action") {
        Some(v) => v
            .str()
            .ok_or_else(|| "`action` must be a string".to_string())?,
        None => default_action,
    };
    match action {
        "set" => {
            let raw_target = param(params, req, "target")
                .and_then(Json::str)
                .ok_or_else(|| "`watch` requires string `target`".to_string())?;
            let (canonical, targets) = watch::target(s, view.host, raw_target)?;
            let parsed_cond = parse_condition(params, req, s, view)?;
            s.watches.insert(
                canonical,
                watch::Watch {
                    targets,
                    cond: parsed_cond,
                    enabled: true,
                },
            );
        }
        "clear" | "remove" | "delete" => {
            if parse_bool_flag(params, req, "all")? {
                s.watches.clear();
            } else {
                let raw_target = param(params, req, "target")
                    .and_then(Json::str)
                    .ok_or_else(|| {
                        "`watch` clear requires string `target` (or `all: true`)".to_string()
                    })?;
                let (canonical, _) = watch::target(s, view.host, raw_target)?;
                if s.watches.remove(&canonical).is_none() {
                    return Err(format!("unknown watch `{canonical}`"));
                }
            }
        }
        "list" => {}
        other => {
            return Err(format!(
                "unknown watch action `{other}`: use `set`, `clear`, or `list`"
            ));
        }
    }
    Ok(Outcome {
        diff_range: default_diff_range(s),
        stopped_reason: s.phase().into(),
        extra: Some(format!("\"watches\":{}", watches_json(s))),
        quit: false,
    })
}

pub(super) fn dispatch(
    method: &str,
    params: &Json,
    req: &Json,
    s: &mut Session,
    view: &View<'_>,
    rpc: &mut RpcState,
) -> Result<Outcome, String> {
    match method {
        "step" => {
            let count = parse_count(params, req)?;
            let before = s.cursor;
            rpc.direction = "forward";
            s.navigate(Nav::Step, count, &view.locations);
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: move_reason(s, true, "step"),
                extra: None,
                quit: false,
            })
        }
        "step_back" | "rstep" | "back" => {
            let count = parse_count(params, req)?;
            let before = s.cursor;
            rpc.direction = "backward";
            s.navigate(Nav::Back, count, &view.locations);
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: move_reason(s, false, "step_back"),
                extra: None,
                quit: false,
            })
        }
        "continue" | "cont" => {
            let before = s.cursor;
            rpc.direction = "forward";
            s.navigate(Nav::Continue, 1, &view.locations);
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: move_reason(s, true, "completed"),
                extra: None,
                quit: false,
            })
        }
        "reverse_continue" | "rcontinue" | "rcont" => {
            let before = s.cursor;
            rpc.direction = "backward";
            s.navigate(Nav::Rcontinue, 1, &view.locations);
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: move_reason(s, false, "entry"),
                extra: None,
                quit: false,
            })
        }
        "goto" => {
            let v =
                param(params, req, "step").ok_or_else(|| "`goto` requires `step`".to_string())?;
            let step = s.resolve_step(&parse_step_ref(v)?)?;
            let before = s.cursor;
            s.jump(step, &view.locations)?;
            rpc.direction = if step < before { "backward" } else { "forward" };
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: "goto".into(),
                extra: None,
                quit: false,
            })
        }
        "restart" => {
            let before = s.cursor;
            rpc.direction = "backward";
            s.jump(0, &view.locations)?;
            Ok(Outcome {
                diff_range: (before, s.cursor),
                stopped_reason: "entry".into(),
                extra: None,
                quit: false,
            })
        }
        "breakpoint_set" => handle_breakpoint_set(params, req, s, view),
        "breakpoint_clear" => handle_breakpoint_clear(params, req, s),
        "breakpoints" => Ok(Outcome {
            diff_range: default_diff_range(s),
            stopped_reason: s.phase().into(),
            extra: Some(format!("\"breakpoints\":{}", breakpoints_json(s))),
            quit: false,
        }),
        "state" => {
            let extra = if let Some(p_val) = param(params, req, "path") {
                let p = p_val
                    .str()
                    .ok_or_else(|| "`path` must be a string".to_string())?;
                let shown = path::show(s, view.host, Some(p)).or_else(|e| {
                    s.names
                        .iter()
                        .position(|n| n == p)
                        .map(|i| format!("{p} = {}", s.state.vars[i].w))
                        .ok_or(e)
                })?;
                Some(format!("\"value\":{}", string(shown.trim_end())))
            } else {
                None
            };
            Ok(Outcome {
                diff_range: default_diff_range(s),
                stopped_reason: s.phase().into(),
                extra,
                quit: false,
            })
        }
        "diff" => {
            let (from, to) = match (param(params, req, "from"), param(params, req, "to")) {
                (None, None) => default_diff_range(s),
                (Some(f), None) => (s.resolve_step(&parse_step_ref(f)?)?, s.cursor),
                (Some(f), Some(t)) => (
                    s.resolve_step(&parse_step_ref(f)?)?,
                    s.resolve_step(&parse_step_ref(t)?)?,
                ),
                (None, Some(t)) => (
                    s.prev_cursor.unwrap_or(0),
                    s.resolve_step(&parse_step_ref(t)?)?,
                ),
            };
            let max = s.report.events.len();
            if from > max || to > max {
                return Err("step is outside the retained trace".into());
            }
            Ok(Outcome {
                diff_range: (from, to),
                stopped_reason: s.phase().into(),
                extra: None,
                quit: false,
            })
        }
        "watch" | "unwatch" | "watch_clear" | "watches" => {
            handle_watch(method, params, req, s, view)
        }
        "audit" => {
            let proc_filter = param(params, req, "proc")
                .map(|v| v.str().ok_or_else(|| "`proc` must be a string".to_string()))
                .transpose()?;
            let audit = audit_json(s, view, proc_filter)?;
            Ok(Outcome {
                diff_range: default_diff_range(s),
                stopped_reason: s.phase().into(),
                extra: Some(format!("\"audit\":{audit}")),
                quit: false,
            })
        }
        "quit" | "exit" => Ok(Outcome {
            diff_range: default_diff_range(s),
            stopped_reason: "quit".into(),
            extra: None,
            quit: true,
        }),
        other => Err(format!("unknown RPC method `{other}`")),
    }
}

#![doc = "Newline-delimited JSON-RPC transport loop for `recant debug --rpc`."]

use super::{
    engine::Session,
    render::View,
    rpc_json::{RpcReply, response_line},
    rpc_verbs::{RpcState, default_diff_range, dispatch},
};
use crate::bench::baseline_json::{Json, parse};
use crate::exit::Exit;
use crate::stages;
use std::io::{BufRead, Write};

fn write_line(line: &str) -> Result<(), Exit> {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle
        .write_all(line.as_bytes())
        .and_then(|()| handle.flush())
        .map_err(|_| Exit::Io)
}

fn send_error(
    session: &Session,
    view: &View<'_>,
    rpc: &RpcState,
    id_json: &str,
    method: Option<&str>,
    error: &str,
) -> Result<bool, Exit> {
    let reply = RpcReply {
        ok: false,
        id_json,
        method,
        direction: rpc.direction,
        diff_range: default_diff_range(session),
        stopped_reason: "error",
        error: Some(error),
        extra: None,
    };
    write_line(&response_line(session, view, &reply))?;
    Ok(false)
}

pub(super) fn run(
    session: &mut Session,
    view: &View<'_>,
    script: Option<&str>,
    initial_backward: bool,
) -> Result<Exit, Exit> {
    let mut rpc = RpcState {
        direction: if initial_backward {
            "backward"
        } else {
            "forward"
        },
    };
    if let Some(text) = script {
        for raw in text.lines() {
            if handle_line(raw, session, view, &mut rpc)? {
                break;
            }
        }
        return Ok(Exit::Ok);
    }
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    loop {
        let mut line = String::new();
        let read = input
            .read_line(&mut line)
            .map_err(|e| stages::fail(Exit::Io, e))?;
        if read == 0 {
            break;
        }
        if handle_line(&line, session, view, &mut rpc)? {
            break;
        }
    }
    Ok(Exit::Ok)
}

fn handle_line(
    raw: &str,
    session: &mut Session,
    view: &View<'_>,
    rpc: &mut RpcState,
) -> Result<bool, Exit> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let req = match parse(trimmed) {
        Ok(Json::Obj(fields)) => Json::Obj(fields),
        Ok(_) => {
            return send_error(
                session,
                view,
                rpc,
                "null",
                None,
                "request must be a JSON object",
            );
        }
        Err(err) => {
            let msg = format!("invalid JSON: {err}");
            return send_error(session, view, rpc, "null", None, &msg);
        }
    };
    let id_json = match req.get("id") {
        Some(v) => match v.scalar_json() {
            Ok(raw_id) => raw_id,
            Err(err) => return send_error(session, view, rpc, "null", None, &err),
        },
        None => "null".into(),
    };
    let method = req
        .get("method")
        .or_else(|| req.get("op"))
        .or_else(|| req.get("cmd"))
        .and_then(Json::str);
    let Some(method) = method else {
        return send_error(
            session,
            view,
            rpc,
            &id_json,
            None,
            "missing string field `method`",
        );
    };
    let params = match req.get("params") {
        Some(Json::Obj(_)) => req.get("params").unwrap_or(&req),
        Some(Json::Null) | None => &req,
        Some(_) => {
            return send_error(
                session,
                view,
                rpc,
                &id_json,
                Some(method),
                "`params` must be a JSON object",
            );
        }
    };
    match dispatch(method, params, &req, session, view, rpc) {
        Ok(outcome) => {
            let reply = RpcReply {
                ok: true,
                id_json: &id_json,
                method: Some(method),
                direction: rpc.direction,
                diff_range: outcome.diff_range,
                stopped_reason: &outcome.stopped_reason,
                error: None,
                extra: outcome.extra,
            };
            write_line(&response_line(session, view, &reply))?;
            Ok(outcome.quit)
        }
        Err(err) => send_error(session, view, rpc, &id_json, Some(method), &err),
    }
}

use crate::handlers::{Fault, Session};
use crate::json::{self, Json, number, object, string};
use std::io::{self, BufRead, Read, Write};

const MAX_HEADER: usize = 8192;
const MAX_BODY: u64 = 16 * 1024 * 1024;

pub(crate) fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<u8> {
    let mut session = Session::default();
    while let Some(body) = read(&mut input)? {
        let mut notices = Vec::new();
        let response = match json::parse(&body) {
            Some(Json::Array(items)) if !items.is_empty() => {
                let mut replies = Vec::new();
                for item in &items {
                    if let Some(reply) = dispatch(&mut session, item, &mut notices) {
                        replies.push(reply);
                    }
                    if session.exit.is_some() {
                        break;
                    }
                }
                (!replies.is_empty()).then_some(Json::Array(replies))
            }
            Some(message) => dispatch(&mut session, &message, &mut notices),
            None => Some(error(Json::Null, Fault(-32700, "Parse error"))),
        };
        for notice in notices {
            write(&mut output, &notice)?;
        }
        if let Some(response) = response {
            write(&mut output, &response)?;
        }
        if let Some(code) = session.exit {
            return Ok(code);
        }
    }
    Ok(0)
}

fn dispatch(session: &mut Session, message: &Json, notices: &mut Vec<Json>) -> Option<Json> {
    let id = message.get("id");
    let method = message.get("method").and_then(Json::str);
    let valid_id = id.is_none_or(|id| {
        matches!(
            id,
            Json::Int(_) | Json::Number(_) | Json::String(_) | Json::Null
        )
    });
    if message.get("jsonrpc").and_then(Json::str) != Some("2.0") || !valid_id {
        return Some(error(Json::Null, Fault(-32600, "Invalid Request")));
    }
    let Some(method) = method else {
        if id.is_some()
            && message.get("method").is_none()
            && (message.get("result").is_some() ^ message.get("error").is_some())
        {
            return None;
        }
        return Some(error(Json::Null, Fault(-32600, "Invalid Request")));
    };
    let params = message.get("params").unwrap_or(&Json::Null);
    match id {
        Some(id) => {
            let reply = session.request(method, params, notices);
            Some(match reply {
                Ok(result) => object([
                    ("jsonrpc", string("2.0")),
                    ("id", id.clone()),
                    ("result", result),
                ]),
                Err(fault) => error(id.clone(), fault),
            })
        }
        None => {
            session.notify(method, params, notices);
            None
        }
    }
}

fn error(id: Json, Fault(code, message): Fault) -> Json {
    object([
        ("jsonrpc", string("2.0")),
        ("id", id),
        (
            "error",
            object([("code", number(code)), ("message", string(message))]),
        ),
    ])
}

fn read(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let mut length = None;
    let mut remaining = MAX_HEADER;
    loop {
        let mut line = String::new();
        let count = input.take(remaining as u64).read_line(&mut line)?;
        if count == 0 && remaining == MAX_HEADER {
            return Ok(None);
        }
        remaining -= count;
        if line == "\r\n" {
            break;
        }
        let (key, value) = line
            .strip_suffix("\r\n")
            .and_then(|line| line.split_once(':'))
            .ok_or_else(|| invalid("Invalid LSP header"))?;
        if key.eq_ignore_ascii_case("Content-Length") {
            let value = value.trim_matches([' ', '\t']);
            if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("Invalid Content-Length"));
            }
            length = Some(
                value
                    .parse::<u64>()
                    .map_err(|_| invalid("Invalid Content-Length"))?,
            );
        }
    }
    let length = length.ok_or_else(|| invalid("Missing Content-Length"))?;
    if length > MAX_BODY {
        return Err(invalid("Content-Length exceeds limit"));
    }
    let mut body = Vec::new();
    input.take(length).read_to_end(&mut body)?;
    if body.len() as u64 != length {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Truncated LSP body",
        ));
    }
    Ok(Some(body))
}

fn write(output: &mut impl Write, message: &Json) -> io::Result<()> {
    let body = message.encode();
    write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
    output.write_all(body.as_bytes())?;
    output.flush()
}

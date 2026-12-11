use crate::analysis::Analysis;
use crate::features::{self, SHOW_HINT};
use crate::imports::{Buffer, Buffers, path_key};
use crate::json::{Json, number, object, string};
use crate::utf16::{Position, file_path};
use crate::{formatting, highlight, inlay_hints, references, rename, semantic_tokens};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    BeforeInitialize,
    Running,
    Shutdown,
}

#[derive(Default)]
pub(crate) struct Session {
    state: State,
    buffers: Buffers,
    analyses: BTreeMap<String, Analysis>,
    pub(crate) exit: Option<u8>,
}

pub(crate) struct Fault(pub(crate) i32, pub(crate) &'static str);

pub(crate) const INVALID_PARAMS: Fault = Fault(-32602, "Invalid params");

impl Session {
    pub(crate) fn request(
        &mut self,
        method: &str,
        params: &Json,
        notices: &mut Vec<Json>,
    ) -> Result<Json, Fault> {
        if self.state == State::Shutdown {
            return Err(Fault(-32600, "Server has shut down"));
        }
        if method == "initialize" {
            if self.state != State::BeforeInitialize {
                return Err(Fault(-32600, "Server is already initialized"));
            }
            if !matches!(params, Json::Object(_)) {
                return Err(INVALID_PARAMS);
            }
            self.state = State::Running;
            return Ok(capabilities());
        }
        if self.state == State::BeforeInitialize {
            return Err(Fault(-32002, "Server not initialized"));
        }
        if !matches!(params, Json::Object(_) | Json::Array(_) | Json::Null)
            && !matches!(
                method,
                "textDocument/typeDefinition"
                    | "textDocument/prepareCallHierarchy"
                    | "callHierarchy/incomingCalls"
                    | "callHierarchy/outgoingCalls"
                    | "textDocument/codeLens"
            )
        {
            return Err(INVALID_PARAMS);
        }
        match method {
            "shutdown" => {
                self.state = State::Shutdown;
                Ok(Json::Null)
            }
            "textDocument/rangeFormatting" => {
                if !formatting::valid_options(params) {
                    return Err(INVALID_PARAMS);
                }
                let (start, end) = features::action_range(params).ok_or(INVALID_PARAMS)?;
                let Some(doc) = self.document(params)? else {
                    return Ok(empty());
                };
                let text = &doc.graph.files[0].text;
                for position in [start, end] {
                    let offset = doc.lines[0].offset(text, position).ok_or(INVALID_PARAMS)?;
                    if doc.lines[0].position(text, offset) != position {
                        return Err(INVALID_PARAMS);
                    }
                }
                Ok(crate::range_format::format(doc, start, end))
            }
            "textDocument/onTypeFormatting" => {
                let doc = self.document(params)?;
                crate::on_type_format::handle(doc, params)
            }
            "textDocument/formatting" => {
                if !formatting::valid_options(params) {
                    return Err(INVALID_PARAMS);
                }
                Ok(self
                    .document(params)?
                    .map_or_else(empty, formatting::format))
            }
            "textDocument/semanticTokens/full" => Ok(self
                .document(params)?
                .map_or_else(|| object([("data", empty())]), semantic_tokens::full)),
            "textDocument/documentHighlight" => Ok(self
                .positioned(params)?
                .map_or_else(empty, |(doc, offset)| highlight::find(doc, offset))),
            "textDocument/linkedEditingRange" => Ok(self
                .positioned(params)?
                .map_or(Json::Null, |(doc, offset)| {
                    crate::linked_editing::find(doc, offset)
                })),
            "textDocument/semanticTokens/range" => {
                let (start, end) = read_range(params)?;
                Ok(self.document(params)?.map_or_else(
                    || object([("data", empty())]),
                    |doc| semantic_tokens::range(doc, start, end),
                ))
            }
            "textDocument/inlayHint" => {
                let (start, end) = read_range(params)?;
                Ok(self
                    .document(params)?
                    .map_or_else(empty, |doc| inlay_hints::find(doc, start, end)))
            }
            "textDocument/references" => {
                let declaration = match params.get("context") {
                    None => true,
                    Some(Json::Object(context)) => match context.get("includeDeclaration") {
                        None => true,
                        Some(Json::Bool(value)) => *value,
                        _ => return Err(INVALID_PARAMS),
                    },
                    _ => return Err(INVALID_PARAMS),
                };
                Ok(self
                    .positioned(params)?
                    .map_or_else(empty, |(doc, offset)| {
                        references::find(doc, offset, &self.analyses, declaration)
                    }))
            }
            "textDocument/implementation" => Ok(self
                .positioned(params)?
                .map_or_else(empty, |(doc, offset)| {
                    crate::implementation::find(doc, offset, &self.analyses)
                })),
            "textDocument/typeDefinition" => Ok(self
                .strict_positioned(params)
                .map_or(Json::Null, |(doc, offset)| {
                    crate::type_definition::find(doc, offset)
                })),
            "textDocument/prepareCallHierarchy" => Ok(self
                .strict_positioned(params)
                .map_or(Json::Null, |(doc, offset)| {
                    crate::call_hierarchy::prepare(doc, offset)
                })),
            "callHierarchy/incomingCalls" | "callHierarchy/outgoingCalls" => {
                Ok(crate::call_hierarchy::calls(
                    &self.analyses,
                    params,
                    method == "callHierarchy/incomingCalls",
                ))
            }
            "textDocument/codeLens" => Ok(self
                .document(params)
                .ok()
                .flatten()
                .map_or_else(empty, |doc| crate::code_lens::find(doc, &self.analyses))),
            "textDocument/prepareRename" => Ok(self
                .positioned(params)?
                .map_or(Json::Null, |(doc, offset)| rename::prepare(doc, offset))),
            "textDocument/rename" => {
                let name = params
                    .get("newName")
                    .and_then(Json::str)
                    .filter(|name| rename::identifier(name))
                    .ok_or(INVALID_PARAMS)?;
                self.positioned(params)?.map_or_else(
                    || Ok(rename::empty()),
                    |(doc, offset)| {
                        rename::edits(doc, offset, name, &self.analyses).ok_or(INVALID_PARAMS)
                    },
                )
            }
            "workspace/symbol" => Ok(crate::workspace_symbols::find(
                &self.analyses,
                params.get("query").and_then(Json::str).unwrap_or(""),
            )),
            "textDocument/diagnostic" => {
                crate::pull_diagnostics::document(self.document(params)?, params)
            }
            "workspace/diagnostic" => {
                crate::pull_diagnostics::workspace(&self.analyses, &self.buffers, params)
            }
            "textDocument/foldingRange" => Ok(self
                .document(params)?
                .map_or_else(empty, crate::folding::find)),
            "textDocument/selectionRange" => Ok(crate::selection_range::find(
                self.document(params).ok().flatten(),
                params,
            )),
            "textDocument/documentLink" => {
                let uri = text_document(params)
                    .and_then(uri)
                    .filter(|uri| crate::document_links::valid_uri(uri))
                    .ok_or(INVALID_PARAMS)?;
                Ok(self
                    .analyses
                    .get(uri)
                    .map_or_else(empty, crate::document_links::find))
            }
            "textDocument/documentSymbol" => {
                Ok(self.document(params)?.map_or_else(empty, features::outline))
            }
            "textDocument/hover" => self.at(params, features::hover, Json::Null),
            "textDocument/signatureHelp" => {
                self.at(params, crate::signature_help::find, Json::Null)
            }
            "textDocument/definition" => self.at(params, features::definition, Json::Null),
            "textDocument/completion" => self.at(params, features::completion, empty()),
            "textDocument/codeAction" => {
                let range = features::action_range(params).ok_or(INVALID_PARAMS)?;
                Ok(self.document(params)?.map_or_else(empty, |doc| {
                    crate::cleanup_actions::actions(doc, params, range)
                }))
            }
            "workspace/executeCommand" => {
                let hint = params
                    .get("arguments")
                    .and_then(Json::array)
                    .and_then(|args| args.first())
                    .and_then(Json::str)
                    .ok_or(INVALID_PARAMS)?;
                if params.get("command").and_then(Json::str) != Some(SHOW_HINT) {
                    return Err(INVALID_PARAMS);
                }
                notices.push(notification(
                    "window/showMessage",
                    object([("type", number(3)), ("message", string(hint))]),
                ));
                Ok(Json::Null)
            }
            _ => Err(Fault(-32601, "Method not found")),
        }
    }

    fn at(
        &self,
        params: &Json,
        feature: fn(&Analysis, usize) -> Json,
        fallback: Json,
    ) -> Result<Json, Fault> {
        let position = params
            .get("position")
            .and_then(Position::read)
            .ok_or(INVALID_PARAMS)?;
        let Some(doc) = self.document(params)? else {
            return Ok(fallback);
        };
        let offset = doc.lines[0]
            .offset(&doc.graph.files[0].text, position)
            .ok_or(INVALID_PARAMS)?;
        Ok(feature(doc, offset))
    }

    fn strict_positioned(&self, params: &Json) -> Option<(&Analysis, usize)> {
        let (doc, offset) = self.positioned(params).ok().flatten()?;
        let requested = Position::read(params.get("position")?)?;
        (doc.lines[0].position(&doc.graph.files[0].text, offset) == requested)
            .then_some((doc, offset))
    }

    fn positioned(&self, params: &Json) -> Result<Option<(&Analysis, usize)>, Fault> {
        let position = params
            .get("position")
            .and_then(Position::read)
            .ok_or(INVALID_PARAMS)?;
        Ok(self.document(params)?.and_then(|doc| {
            doc.lines[0]
                .offset(&doc.graph.files[0].text, position)
                .map(|offset| (doc, offset))
        }))
    }

    fn document(&self, params: &Json) -> Result<Option<&Analysis>, Fault> {
        let uri = text_document(params).and_then(uri).ok_or(INVALID_PARAMS)?;
        Ok(self.analyses.get(uri))
    }

    pub(crate) fn notify(&mut self, method: &str, params: &Json, notices: &mut Vec<Json>) {
        if method == "exit" {
            self.exit = Some(u8::from(self.state != State::Shutdown));
            return;
        }
        if self.state != State::Running {
            return;
        }
        let Some(document) = text_document(params) else {
            return;
        };
        let Some(uri) = uri(document) else { return };
        match method {
            "textDocument/didOpen" => {
                let Some(text) = document.get("text").and_then(Json::str) else {
                    return;
                };
                let Some(version) = version(document) else {
                    return;
                };
                self.buffers.insert(
                    uri.into(),
                    Buffer {
                        text: text.into(),
                        version,
                    },
                );
            }
            "textDocument/didChange" => {
                let Some(buffer) = self.buffers.get_mut(uri) else {
                    return;
                };
                let Some(version) = version(document).filter(|version| *version > buffer.version)
                else {
                    return;
                };
                let Some(changes) = params.get("contentChanges").and_then(Json::array) else {
                    return;
                };
                if changes.iter().any(|change| {
                    change.get("range").is_some()
                        || change.get("text").and_then(Json::str).is_none()
                }) {
                    return;
                }
                let Some(text) = changes
                    .last()
                    .and_then(|change| change.get("text"))
                    .and_then(Json::str)
                else {
                    return;
                };
                *buffer = Buffer {
                    text: text.into(),
                    version,
                };
            }
            "textDocument/didClose" => {
                self.buffers.remove(uri);
                self.analyses.remove(uri);
                notices.push(publish(uri, None, Vec::new()));
            }
            _ => return,
        }
        self.refresh(uri, notices);
    }

    fn refresh(&mut self, uri: &str, notices: &mut Vec<Json>) {
        let mut refresh = Vec::new();
        if self.buffers.contains_key(uri) {
            refresh.push(uri.to_owned());
        }
        if let Some(path) = file_path(uri) {
            let key = path_key(&path);
            refresh.extend(
                self.analyses
                    .iter()
                    .filter(|(other, analysis)| {
                        other.as_str() != uri && analysis.graph.depends_on(&key)
                    })
                    .map(|(uri, _)| uri.clone()),
            );
        }
        for uri in refresh {
            let analysis = Analysis::new(&uri, &self.buffers);
            let diagnostics = analysis
                .diagnostics
                .iter()
                .map(|d| features::diagnostic(&analysis, d))
                .collect();
            notices.push(publish(&uri, Some(self.buffers[&uri].version), diagnostics));
            self.analyses.insert(uri, analysis);
        }
    }
}

fn capabilities() -> Json {
    let supported = Json::Bool(true);
    object([
        (
            "capabilities",
            object([
                ("positionEncoding", string("utf-16")),
                ("documentFormattingProvider", supported.clone()),
                ("documentRangeFormattingProvider", supported.clone()),
                (
                    "documentOnTypeFormattingProvider",
                    crate::on_type_format::capability(),
                ),
                ("referencesProvider", supported.clone()),
                ("documentHighlightProvider", supported.clone()),
                ("linkedEditingRangeProvider", supported.clone()),
                ("inlayHintProvider", supported.clone()),
                (
                    "renameProvider",
                    object([("prepareProvider", supported.clone())]),
                ),
                ("semanticTokensProvider", semantic_tokens::capability()),
                ("textDocumentSync", number(1)),
                ("hoverProvider", supported.clone()),
                (
                    "signatureHelpProvider",
                    object([(
                        "triggerCharacters",
                        Json::Array(vec![string("("), string(",")]),
                    )]),
                ),
                ("definitionProvider", supported.clone()),
                ("typeDefinitionProvider", supported.clone()),
                ("implementationProvider", supported.clone()),
                ("callHierarchyProvider", supported.clone()),
                (
                    "codeLensProvider",
                    object([("resolveProvider", Json::Bool(false))]),
                ),
                ("documentSymbolProvider", supported.clone()),
                ("documentLinkProvider", object([])),
                ("workspaceSymbolProvider", supported.clone()),
                ("foldingRangeProvider", supported.clone()),
                ("selectionRangeProvider", supported.clone()),
                ("diagnosticProvider", crate::pull_diagnostics::capability()),
                ("codeActionProvider", supported),
                (
                    "completionProvider",
                    object([(
                        "triggerCharacters",
                        Json::Array(vec![string("."), string(":")]),
                    )]),
                ),
                (
                    "executeCommandProvider",
                    object([("commands", Json::Array(vec![string(SHOW_HINT)]))]),
                ),
            ]),
        ),
        (
            "serverInfo",
            object([
                ("name", string("recant-lsp")),
                ("version", string(env!("CARGO_PKG_VERSION"))),
            ]),
        ),
    ])
}

fn text_document(params: &Json) -> Option<&Json> {
    params.get("textDocument")
}

fn read_range(params: &Json) -> Result<(Position, Position), Fault> {
    let range = params.get("range").ok_or(INVALID_PARAMS)?;
    let read = |name| {
        range
            .get(name)
            .and_then(Position::read)
            .ok_or(INVALID_PARAMS)
    };
    Ok((read("start")?, read("end")?))
}

fn uri(document: &Json) -> Option<&str> {
    document.get("uri")?.str()
}

fn version(document: &Json) -> Option<i32> {
    document.get("version")?.integer()
}

fn empty() -> Json {
    Json::Array(Vec::new())
}

fn notification(method: &str, params: Json) -> Json {
    object([
        ("jsonrpc", string("2.0")),
        ("method", string(method)),
        ("params", params),
    ])
}

fn publish(uri: &str, version: Option<i32>, diagnostics: Vec<Json>) -> Json {
    let uri = string(uri);
    let diagnostics = Json::Array(diagnostics);
    let params = match version {
        Some(version) => object([
            ("uri", uri),
            ("version", number(version)),
            ("diagnostics", diagnostics),
        ]),
        None => object([("uri", uri), ("diagnostics", diagnostics)]),
    };
    notification("textDocument/publishDiagnostics", params)
}

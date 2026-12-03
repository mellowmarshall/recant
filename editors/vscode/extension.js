'use strict';

const { spawn } = require('child_process');
const vscode = require('vscode');

const HINT_COMMAND = 'recant.showDiagnosticHint';
let activeClient = null;

function toLspPos(pos) {
  return { line: pos.line, character: pos.character };
}

function toVsRange(r) {
  return new vscode.Range(
    new vscode.Position(r.start.line, r.start.character),
    new vscode.Position(r.end.line, r.end.character),
  );
}

function toVsSeverity(sev) {
  if (sev === 1) return vscode.DiagnosticSeverity.Error;
  if (sev === 2) return vscode.DiagnosticSeverity.Warning;
  if (sev === 3) return vscode.DiagnosticSeverity.Information;
  return vscode.DiagnosticSeverity.Hint;
}

function toVsSymbolKind(kind) {
  if (kind === 12) return vscode.SymbolKind.Function;
  if (kind === 23) return vscode.SymbolKind.Struct;
  if (kind === 14) return vscode.SymbolKind.Constant;
  if (kind === 18) return vscode.SymbolKind.Array;
  return vscode.SymbolKind.Variable;
}

function toVsCompletionKind(kind) {
  if (kind === 3) return vscode.CompletionItemKind.Function;
  if (kind === 22) return vscode.CompletionItemKind.Struct;
  if (kind === 21) return vscode.CompletionItemKind.Constant;
  if (kind === 5) return vscode.CompletionItemKind.Field;
  if (kind === 14) return vscode.CompletionItemKind.Keyword;
  if (kind === 25) return vscode.CompletionItemKind.TypeParameter;
  return vscode.CompletionItemKind.Variable;
}

function toVsSymbol(sym) {
  const item = new vscode.DocumentSymbol(
    sym.name,
    sym.detail || '',
    toVsSymbolKind(sym.kind),
    toVsRange(sym.range),
    toVsRange(sym.selectionRange),
  );
  if (Array.isArray(sym.children)) {
    item.children = sym.children.map(toVsSymbol);
  }
  return item;
}

function createClient(command, diagnostics) {
  const proc = spawn(command, [], { stdio: ['pipe', 'pipe', 'pipe'] });
  let nextId = 1;
  let buffer = Buffer.alloc(0);
  let ready = null;
  let closed = false;
  const pending = new Map();

  if (proc.stdin) proc.stdin.on('error', () => {});
  if (proc.stderr) proc.stderr.resume();

  function closeClient(reason) {
    if (closed) return;
    closed = true;
    const err = reason instanceof Error ? reason : new Error(String(reason));
    for (const { reject } of pending.values()) {
      reject(err);
    }
    pending.clear();
  }

  function sendRaw(message) {
    if (closed || !proc.stdin || proc.stdin.destroyed || !proc.stdin.writable) return;
    const body = Buffer.from(JSON.stringify(message), 'utf8');
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, 'ascii');
    try {
      proc.stdin.write(Buffer.concat([header, body]));
    } catch (err) {
      closeClient(err);
    }
  }

  function handleMessage(msg) {
    if (msg.id !== undefined && pending.has(msg.id)) {
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(msg.error.message || 'LSP error'));
      else resolve(msg.result);
      return;
    }
    if (msg.method === 'textDocument/publishDiagnostics' && msg.params) {
      const uri = vscode.Uri.parse(msg.params.uri);
      const list = (msg.params.diagnostics || []).map((d) => {
        const diag = new vscode.Diagnostic(
          toVsRange(d.range),
          d.message,
          toVsSeverity(d.severity),
        );
        if (d.code !== undefined) diag.code = d.code;
        if (d.source) diag.source = d.source;
        return diag;
      });
      diagnostics.set(uri, list);
    } else if (msg.method === 'window/showMessage' && msg.params) {
      const text = msg.params.message || '';
      if (msg.params.type === 1) vscode.window.showErrorMessage(text);
      else if (msg.params.type === 2) vscode.window.showWarningMessage(text);
      else vscode.window.showInformationMessage(text);
    }
  }

  proc.stdout.on('data', (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (true) {
      const sep = buffer.indexOf('\r\n\r\n');
      if (sep === -1) break;
      const header = buffer.slice(0, sep).toString('ascii');
      const match = /Content-Length:\s*(\d+)/i.exec(header);
      if (!match) {
        buffer = buffer.slice(sep + 4);
        continue;
      }
      const len = Number(match[1]);
      if (buffer.length < sep + 4 + len) break;
      const payload = buffer.slice(sep + 4, sep + 4 + len).toString('utf8');
      buffer = buffer.slice(sep + 4 + len);
      try {
        handleMessage(JSON.parse(payload));
      } catch (_) {
        // Ignore malformed server frames.
      }
    }
  });

  proc.on('error', (err) => {
    vscode.window.showErrorMessage(`recant-lsp failed to start (${command}): ${err.message}`);
    closeClient(err);
  });

  proc.on('exit', (code, signal) => {
    closeClient(new Error(`recant-lsp exited (${code ?? signal ?? 'unknown'})`));
  });

  proc.on('close', (code, signal) => {
    closeClient(new Error(`recant-lsp closed (${code ?? signal ?? 'unknown'})`));
  });

  function request(method, params) {
    if (closed) {
      return Promise.reject(new Error('recant-lsp client is closed'));
    }
    const id = nextId++;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      sendRaw({ jsonrpc: '2.0', id, method, params });
    });
  }

  function notify(method, params) {
    if (closed) return;
    sendRaw({ jsonrpc: '2.0', method, params });
  }

  function start() {
    if (!ready) {
      ready = request('initialize', {
        processId: process.pid,
        rootUri: null,
        capabilities: {},
      }).then(() => {
        notify('initialized', {});
      });
      ready.catch(() => {});
    }
    return ready;
  }

  async function stop() {
    if (!closed) {
      let timer = null;
      try {
        await Promise.race([
          request('shutdown', null),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error('shutdown timeout')), 1000);
            if (typeof timer.unref === 'function') timer.unref();
          }),
        ]);
        notify('exit', null);
      } catch (_) {
        // Server exited or did not respond to shutdown in time.
      } finally {
        if (timer) clearTimeout(timer);
      }
      closeClient(new Error('recant-lsp client stopped'));
      try {
        proc.kill();
      } catch (_) {
        // Ignore already-exited process.
      }
    }
    diagnostics.clear();
  }

  return { start, stop, request, notify };
}

function activate(context) {
  const cfg = vscode.workspace.getConfiguration('recant');
  const command = cfg.get('lsp.path', 'recant-lsp');
  const diagnostics = vscode.languages.createDiagnosticCollection('recant');
  const client = createClient(command, diagnostics);
  activeClient = client;

  const selector = { language: 'recant' };
  const ready = client.start();

  function openDoc(doc) {
    if (doc.languageId !== 'recant') return;
    ready
      .then(() => {
        client.notify('textDocument/didOpen', {
          textDocument: {
            uri: doc.uri.toString(),
            languageId: 'recant',
            version: doc.version,
            text: doc.getText(),
          },
        });
      })
      .catch(() => {});
  }

  vscode.workspace.textDocuments.forEach(openDoc);

  context.subscriptions.push(
    diagnostics,
    vscode.workspace.onDidOpenTextDocument(openDoc),
    vscode.workspace.onDidChangeTextDocument((event) => {
      const doc = event.document;
      if (doc.languageId !== 'recant') return;
      ready
        .then(() => {
          client.notify('textDocument/didChange', {
            textDocument: { uri: doc.uri.toString(), version: doc.version },
            contentChanges: [{ text: doc.getText() }],
          });
        })
        .catch(() => {});
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId !== 'recant') return;
      ready
        .then(() => {
          client.notify('textDocument/didClose', {
            textDocument: { uri: doc.uri.toString() },
          });
        })
        .catch(() => {});
    }),
    vscode.languages.registerHoverProvider(selector, {
      provideHover: async (doc, pos) => {
        await ready;
        const res = await client.request('textDocument/hover', {
          textDocument: { uri: doc.uri.toString() },
          position: toLspPos(pos),
        });
        if (!res || !res.contents) return null;
        const text = typeof res.contents === 'string'
          ? res.contents
          : (res.contents.value || '');
        const md = new vscode.MarkdownString(text);
        return new vscode.Hover(md, res.range ? toVsRange(res.range) : undefined);
      },
    }),
    vscode.languages.registerDefinitionProvider(selector, {
      provideDefinition: async (doc, pos) => {
        await ready;
        const res = await client.request('textDocument/definition', {
          textDocument: { uri: doc.uri.toString() },
          position: toLspPos(pos),
        });
        if (!res || !res.uri || !res.range) return null;
        return new vscode.Location(vscode.Uri.parse(res.uri), toVsRange(res.range));
      },
    }),
    vscode.languages.registerDocumentSymbolProvider(selector, {
      provideDocumentSymbols: async (doc) => {
        await ready;
        const res = await client.request('textDocument/documentSymbol', {
          textDocument: { uri: doc.uri.toString() },
        });
        return Array.isArray(res) ? res.map(toVsSymbol) : [];
      },
    }),
    vscode.languages.registerCompletionItemProvider(selector, {
      provideCompletionItems: async (doc, pos) => {
        await ready;
        const res = await client.request('textDocument/completion', {
          textDocument: { uri: doc.uri.toString() },
          position: toLspPos(pos),
        });
        if (!Array.isArray(res)) return [];
        return res.map((entry) => {
          const item = new vscode.CompletionItem(
            entry.label,
            toVsCompletionKind(entry.kind),
          );
          if (entry.detail) item.detail = entry.detail;
          return item;
        });
      },
    }, '.'),
    vscode.languages.registerCodeActionsProvider(selector, {
      provideCodeActions: async (doc, range, ctx) => {
        await ready;
        const res = await client.request('textDocument/codeAction', {
          textDocument: { uri: doc.uri.toString() },
          range: { start: toLspPos(range.start), end: toLspPos(range.end) },
          context: {
            diagnostics: ctx.diagnostics.map((d) => ({
              range: { start: toLspPos(d.range.start), end: toLspPos(d.range.end) },
              message: d.message,
              code: d.code,
              source: d.source,
            })),
          },
        });
        if (!Array.isArray(res)) return [];
        return res.map((entry) => {
          const action = new vscode.CodeAction(entry.title, vscode.CodeActionKind.QuickFix);
          if (entry.command) {
            action.command = {
              command: entry.command.command,
              title: entry.command.title || entry.title,
              arguments: entry.command.arguments || [],
            };
          }
          return action;
        });
      },
    }),
    vscode.commands.registerCommand(HINT_COMMAND, async (...args) => {
      await ready;
      await client.request('workspace/executeCommand', {
        command: HINT_COMMAND,
        arguments: args,
      });
    }),
  );
}

async function deactivate() {
  if (activeClient) {
    const client = activeClient;
    activeClient = null;
    await client.stop();
  }
}

module.exports = { activate, deactivate };

#![doc = "Manual page generator (`recant man [TOOL] [--out DIR]`) producing roff `man(7)` pages for `recant`, `recant-emu`, `recant-fmt`, and `recant-lsp`."]

use crate::exit::Exit;
use crate::{man_pages, stages};
use std::fs;
use std::path::Path;

#[doc = "Usage text for `recant man` in `recant --help`."]
pub const USAGE: &str = "  recant man [recant|recant-emu|recant-fmt|recant-lsp] [--out DIR]\n";

#[doc = "Supported Recant CLI tools with generated section 1 man pages."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    #[doc = "Main compiler and analysis driver (`recant`)."]
    Recant,
    #[doc = "PISA-T reversible assembly emulator (`recant-emu`)."]
    Emu,
    #[doc = "Canonical `.rc` source formatter (`recant-fmt`)."]
    Fmt,
    #[doc = "Language Server Protocol daemon (`recant-lsp`)."]
    Lsp,
}

impl Tool {
    #[doc = "Every supported tool in output order."]
    pub const ALL: [Tool; 4] = [Tool::Recant, Tool::Emu, Tool::Fmt, Tool::Lsp];

    #[doc = "Binary name."]
    pub const fn name(self) -> &'static str {
        match self {
            Tool::Recant => "recant",
            Tool::Emu => "recant-emu",
            Tool::Fmt => "recant-fmt",
            Tool::Lsp => "recant-lsp",
        }
    }

    #[doc = "Output man page filename (`<tool>.1`)."]
    pub const fn file_name(self) -> &'static str {
        match self {
            Tool::Recant => "recant.1",
            Tool::Emu => "recant-emu.1",
            Tool::Fmt => "recant-fmt.1",
            Tool::Lsp => "recant-lsp.1",
        }
    }

    fn parse_name(name: &str) -> Option<Self> {
        match name {
            "recant" => Some(Tool::Recant),
            "recant-emu" => Some(Tool::Emu),
            "recant-fmt" => Some(Tool::Fmt),
            "recant-lsp" => Some(Tool::Lsp),
            _ => None,
        }
    }
}

#[doc = "Parsed `recant man` command."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManCmd {
    #[doc = "Specific tool to render; `None` defaults to `recant` on stdout or all four with `--out`."]
    pub tool: Option<Tool>,
    #[doc = "Output directory; `None` prints one page to stdout."]
    pub out: Option<String>,
}

#[doc = "Parse arguments after `recant man`."]
pub fn parse(rest: &[String]) -> Result<ManCmd, String> {
    let mut tool = None;
    let mut out = None;
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => {
                if out.is_some() {
                    return Err("`--out` is given twice".into());
                }
                let dir = it
                    .next()
                    .filter(|d| !d.is_empty())
                    .ok_or("`--out` needs a directory")?;
                out = Some(dir.clone());
            }
            a if a.starts_with('-') => return Err(format!("`man` takes no flag `{a}`")),
            a => {
                if tool.is_some() {
                    return Err(format!("`man` takes at most one tool, not `{a}`"));
                }
                tool = Some(Tool::parse_name(a).ok_or_else(|| {
                    format!("unknown tool `{a}`: recant, recant-emu, recant-fmt or recant-lsp")
                })?);
            }
        }
    }
    Ok(ManCmd { tool, out })
}

#[doc = "Execute `recant man`."]
pub fn command(c: &ManCmd) -> Result<Exit, Exit> {
    match &c.out {
        None => {
            let page = render(c.tool.unwrap_or(Tool::Recant));
            stages::say(&page)?;
        }
        Some(dir) => {
            let root = Path::new(dir);
            fs::create_dir_all(root).map_err(|e| stages::fail(Exit::Io, format!("{dir}: {e}")))?;
            let tools: &[Tool] = match c.tool {
                Some(ref t) => std::slice::from_ref(t),
                None => &Tool::ALL,
            };
            for &t in tools {
                let path = root.join(t.file_name());
                fs::write(&path, render(t))
                    .map_err(|e| stages::fail(Exit::Io, format!("{}: {e}", path.display())))?;
            }
        }
    }
    Ok(Exit::Ok)
}

#[doc = "Render a valid roff (`man(7)`) page for `tool`."]
pub fn render(tool: Tool) -> String {
    match tool {
        Tool::Recant => man_pages::render_recant(),
        Tool::Emu => man_pages::render_emu(),
        Tool::Fmt => man_pages::render_fmt(),
        Tool::Lsp => man_pages::render_lsp(),
    }
}

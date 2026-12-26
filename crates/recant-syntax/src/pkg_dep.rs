#![doc = "Remote git and URL dependency specifications and validation for `recant.toml`."]

use crate::pkg_sha256::is_sha256_hex;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[doc = "The requested revision selector for a Git dependency."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRef {
    #[doc = "Track the repository's default HEAD."]
    Head,
    #[doc = "Pin a specific commit OID or revision expression."]
    Rev(String),
    #[doc = "Select a named Git tag."]
    Tag(String),
    #[doc = "Select a named Git branch."]
    Branch(String),
}

impl GitRef {
    #[doc = "Canonical selector string stored in `recant.lock`."]
    pub fn selector(&self) -> String {
        match self {
            Self::Head => "head".into(),
            Self::Rev(r) => format!("rev:{r}"),
            Self::Tag(t) => format!("tag:{t}"),
            Self::Branch(b) => format!("branch:{b}"),
        }
    }
}

#[doc = "A remote package dependency declared in `[dependencies]`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteDependency {
    #[doc = "A Git repository dependency with an optional revision selector."]
    Git {
        #[doc = "The repository URL (`file://`, `https://`, `http://`, `ssh://`, or `git://`)."]
        url: String,
        #[doc = "The selected branch, tag, revision, or default HEAD."]
        reference: GitRef,
    },
    #[doc = "A content-verified single-file URL dependency."]
    Url {
        #[doc = "The file URL (`file://`, `https://`, or `http://`)."]
        url: String,
        #[doc = "The required lowercase 64-hex-digit SHA-256 digest of the file bytes."]
        sha256: String,
        #[doc = "The sanitized leaf filename materialized inside the dependency cache directory."]
        filename: String,
    },
}

impl RemoteDependency {
    #[doc = "The source URL of this dependency."]
    pub fn source(&self) -> &str {
        match self {
            Self::Git { url, .. } | Self::Url { url, .. } => url,
        }
    }
}

pub(crate) enum ParsedDep {
    Path(PathBuf),
    Remote(RemoteDependency),
}

pub(crate) fn parse_inline_dep(entries: &[(String, String)]) -> Result<ParsedDep, String> {
    if entries.is_empty() {
        return Err("a dependency table requires 'path', 'git', or 'url'".into());
    }
    let mut fields = BTreeMap::new();
    for (k, v) in entries {
        if fields.insert(k.as_str(), v.as_str()).is_some() {
            return Err(format!("duplicate dependency key {k:?}"));
        }
    }
    let kind_count = usize::from(fields.contains_key("path"))
        + usize::from(fields.contains_key("git"))
        + usize::from(fields.contains_key("url"));
    if kind_count == 0 {
        return Err("a dependency table requires 'path', 'git', or 'url'".into());
    }
    if kind_count > 1 {
        return Err("a dependency cannot combine 'path', 'git', and 'url'".into());
    }
    if let Some(path) = fields.remove("path") {
        if let Some((extra, _)) = fields.into_iter().next() {
            return Err(format!("path dependency does not accept key {extra:?}"));
        }
        return Ok(ParsedDep::Path(PathBuf::from(path)));
    }
    if let Some(url) = fields.remove("git") {
        validate_url(url, &["file://", "https://", "http://", "ssh://", "git://"])?;
        let rev = fields.remove("rev");
        let tag = fields.remove("tag");
        let branch = fields.remove("branch");
        if let Some((extra, _)) = fields.into_iter().next() {
            return Err(format!("unknown key {extra:?} in git dependency"));
        }
        let ref_count =
            usize::from(rev.is_some()) + usize::from(tag.is_some()) + usize::from(branch.is_some());
        if ref_count > 1 {
            return Err("git dependency accepts at most one of 'rev', 'tag', or 'branch'".into());
        }
        let reference = if let Some(r) = rev {
            validate_git_ref("rev", r)?;
            GitRef::Rev(r.to_owned())
        } else if let Some(t) = tag {
            validate_git_ref("tag", t)?;
            GitRef::Tag(t.to_owned())
        } else if let Some(b) = branch {
            validate_git_ref("branch", b)?;
            GitRef::Branch(b.to_owned())
        } else {
            GitRef::Head
        };
        return Ok(ParsedDep::Remote(RemoteDependency::Git {
            url: url.to_owned(),
            reference,
        }));
    }
    let url = fields.remove("url").expect("url dependency");
    let sha = fields
        .remove("sha256")
        .ok_or_else(|| "url dependency requires 'sha256'".to_string())?;
    if let Some((extra, _)) = fields.into_iter().next() {
        return Err(format!("unknown key {extra:?} in url dependency"));
    }
    validate_url(url, &["file://", "https://", "http://"])?;
    if !is_sha256_hex(sha) {
        return Err("dependency 'sha256' must be 64 hexadecimal characters".into());
    }
    let filename = extract_url_filename(url)?;
    Ok(ParsedDep::Remote(RemoteDependency::Url {
        url: url.to_owned(),
        sha256: sha.to_ascii_lowercase(),
        filename,
    }))
}

pub(crate) fn validate_url(url: &str, schemes: &[&str]) -> Result<(), String> {
    if url.starts_with('-') {
        return Err(format!("dependency URL {url:?} must not start with '-'"));
    }
    if url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(format!(
            "dependency URL {url:?} must not contain whitespace or control characters"
        ));
    }
    let Some(scheme) = schemes.iter().find(|s| url.starts_with(**s)) else {
        return Err(format!(
            "dependency URL {url:?} must start with one of: {}",
            schemes.join(", ")
        ));
    };
    if url.len() <= scheme.len() {
        return Err(format!("dependency URL {url:?} is missing a target path"));
    }
    Ok(())
}

pub(crate) fn validate_git_ref(kind: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.starts_with('-')
        || value.starts_with('/')
        || value.ends_with('/')
        || value.ends_with('.')
        || value.contains("..")
        || value.contains("@{")
        || value.bytes().any(|b| {
            b <= 0x20 || b == 0x7f || matches!(b, b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\')
        })
    {
        return Err(format!("invalid git {kind} {value:?}"));
    }
    Ok(())
}

pub(crate) fn validate_filename(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(format!("invalid dependency filename {name:?}"));
    }
    Ok(())
}

pub(crate) fn extract_url_filename(url: &str) -> Result<String, String> {
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let raw_leaf = without_query
        .rsplit('/')
        .next()
        .ok_or_else(|| format!("url dependency {url:?} has no filename"))?;
    let leaf = percent_decode(raw_leaf)?;
    validate_filename(&leaf)?;
    Ok(leaf)
}

pub(crate) fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("truncated percent-escape in {input:?}"));
            }
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("invalid UTF-8 in URL path {input:?}"))
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex digit in URL percent-escape".into()),
    }
}

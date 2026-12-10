use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::utf16::{file_path, file_uri};

pub(crate) fn valid_uri(uri: &str) -> bool {
    let Some((scheme, _)) = uri.split_once(':') else {
        return false;
    };
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        || uri.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let mut bytes = uri.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%'
            && !(bytes.next().is_some_and(|b| b.is_ascii_hexdigit())
                && bytes.next().is_some_and(|b| b.is_ascii_hexdigit()))
        {
            return false;
        }
    }
    !scheme.eq_ignore_ascii_case("file") || file_path(uri).is_some()
}

pub(crate) fn find(doc: &Analysis) -> Json {
    let source = &doc.graph.files[0];
    Json::Array(
        source
            .imports
            .iter()
            .filter_map(|import| {
                let target = &doc.graph.files[import.target?];
                let uri = file_path(&target.uri)
                    .and_then(|path| path.canonicalize().ok())
                    .map(|path| file_uri(&path))
                    .or_else(|| valid_uri(&target.uri).then(|| target.uri.clone()))?;
                Some(object([
                    ("range", doc.lines[0].range(&source.text, import.span)),
                    ("target", string(uri)),
                ]))
            })
            .collect(),
    )
}

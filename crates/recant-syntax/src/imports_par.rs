use super::{Loader, MAX_MODULES};
use crate::file_context::FileContext;
use crate::imports_alias::Import;
use crate::imports_identity::{Target, resolve_probed};
use crate::imports_path::ImportKey;
use crate::imports_within::ResolveProbes;
use crate::parse::parse_tokens;
use std::path::Path;

/// Probes belong to one import edge, including failed resolutions. Publish
/// them at the point the depth-first walk consumes that edge.
pub(super) struct Edge {
    pub(super) target: Result<Target, String>,
    pub(super) probes: ResolveProbes,
}

impl Edge {
    pub(super) fn resolve(file: &FileContext<'_>, root: &Path, raw: &str) -> Self {
        let mut probes = ResolveProbes::default();
        let target = resolve_probed(file, root, raw, &mut probes);
        Self { target, probes }
    }
}

impl Loader {
    /// Only disk readers opt in. Keep remote package resolution, which can
    /// update a lockfile, in traversal order. Descendants can consume a staged
    /// sibling first or exhaust the limit before it is reached. Only load_one
    /// commits a read to the snapshot and charges its bytes.
    pub(super) fn prepare(&mut self, file: &FileContext<'_>, imports: &[Import]) -> Vec<Edge> {
        let remaining = (MAX_MODULES + 1)
            .saturating_sub(self.modules.len() + self.visiting.len() + self.staged.len());
        if file.parallel.threads <= 1 || imports.len().min(remaining) < 2 {
            return Vec::new();
        }
        let mut edges = Vec::new();
        let mut keys = Vec::new();
        for (raw, _, _) in imports.iter().take(remaining) {
            if let Some((package, _)) = raw.split_once('/')
                && file
                    .manifest
                    .as_ref()
                    .is_some_and(|m| m.remote_dependencies.contains_key(package))
            {
                break;
            }
            let edge = Edge::resolve(file, &self.root_dir, raw);
            if let Ok(target) = &edge.target {
                let key = &target.key;
                if !self.parsed.contains_key(key)
                    && !self.sources.contains_key(key)
                    && !self.staged.contains_key(key)
                    && !self.visiting.iter().any(|(k, _)| k == key)
                    && matches!(key, ImportKey::Existing(path) if path.is_file())
                {
                    let source = (file.read)(&target.path).map_err(|err| err.to_string());
                    if source.is_ok() {
                        keys.push(key.clone());
                    }
                    self.staged.insert(key.clone(), source);
                }
            }
            edges.push(edge);
        }
        if keys.len() > 1 {
            let parsed = file.parallel.map(&keys, |key| {
                parse_tokens(self.staged[key].as_deref().expect("read sibling"), true)
            });
            self.parsed.extend(keys.into_iter().zip(parsed));
        }
        edges
    }
}

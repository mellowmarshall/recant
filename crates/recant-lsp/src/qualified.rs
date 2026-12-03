use crate::analysis::{Analysis, Resolved};
use crate::symbols::Class;

impl Analysis {
    fn path_parts(&self, file: usize, end: usize) -> Vec<&str> {
        let tokens = &self.graph.files[file].tokens;
        let mut start = end;
        while start >= 2 && tokens[start - 1].text == "::" {
            start -= 2;
        }
        (start..=end)
            .step_by(2)
            .map(|i| tokens[i].text.as_str())
            .collect()
    }

    fn module(&self, file: usize, alias: &str) -> Option<usize> {
        std::iter::once(file)
            .chain(self.graph.reachable(file))
            .find_map(|id| {
                self.graph.files[id]
                    .imports
                    .iter()
                    .find(|i| i.alias.as_deref() == Some(alias))
                    .and_then(|i| i.target)
            })
    }

    pub(crate) fn qualified(
        &self,
        mut file: usize,
        end: usize,
        offset: usize,
    ) -> Option<Resolved<'_>> {
        let parts = self.path_parts(file, end);
        let mut rest = parts.as_slice();
        let mut imported = false;
        while let [first, tail @ ..] = rest {
            if let Some(target) = self.module(file, first) {
                file = target;
                imported = true;
                rest = tail;
            } else {
                break;
            }
        }
        match rest {
            [name] if imported => std::iter::once(file)
                .chain(self.graph.reachable(file))
                .find_map(|id| {
                    self.indexes[id]
                        .iter()
                        .find(|s| s.exported() && s.name == *name)
                        .map(|symbol| Resolved {
                            file: id,
                            symbol,
                            secret: symbol.secret,
                        })
                }),
            [name] => self.named(file, offset, name, None),
            [owner, name] => {
                let ty = self.named(file, offset, owner, Some(Class::Enum))?;
                let symbol = self.indexes[ty.file].iter().find(|s| {
                    s.class == Class::Variant
                        && s.owner.as_deref() == Some(*owner)
                        && s.name == *name
                })?;
                Some(Resolved {
                    file: ty.file,
                    symbol,
                    secret: false,
                })
            }
            _ => None,
        }
    }

    pub(crate) fn module_members(&self, mut file: usize, end: usize) -> Vec<Resolved<'_>> {
        for part in self.path_parts(file, end) {
            let Some(target) = self.module(file, part) else {
                return Vec::new();
            };
            file = target;
        }
        std::iter::once(file)
            .chain(self.graph.reachable(file))
            .flat_map(|id| {
                self.indexes[id]
                    .iter()
                    .filter(|s| s.exported())
                    .map(move |symbol| Resolved {
                        file: id,
                        symbol,
                        secret: symbol.secret,
                    })
            })
            .collect()
    }
}

use std::collections::HashMap;

pub(crate) struct ScopedMap<V> {
    map: HashMap<String, V>,
    undo: Vec<(String, Option<V>)>,
}

impl<V> ScopedMap<V> {
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::new(),
            undo: Vec::new(),
        }
    }

    pub(crate) fn from_map(map: HashMap<String, V>) -> Self {
        Self {
            map,
            undo: Vec::new(),
        }
    }

    pub(crate) fn mark(&self) -> usize {
        self.undo.len()
    }

    pub(crate) fn insert(&mut self, key: String, value: V) {
        let prev = self.map.insert(key.clone(), value);
        self.undo.push((key, prev));
    }

    pub(crate) fn remove(&mut self, key: &str) {
        if let Some((key, prev)) = self.map.remove_entry(key) {
            self.undo.push((key, Some(prev)));
        }
    }

    pub(crate) fn rollback(&mut self, mark: usize) {
        while self.undo.len() > mark {
            let Some((key, prev)) = self.undo.pop() else {
                break;
            };
            match prev {
                Some(value) => {
                    self.map.insert(key, value);
                }
                None => {
                    self.map.remove(&key);
                }
            }
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&V> {
        self.map.get(key)
    }

    pub(crate) fn iter(&self) -> std::collections::hash_map::Iter<'_, String, V> {
        self.map.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::ScopedMap;
    use std::collections::HashMap;

    #[test]
    fn nested_shadowing_and_removal_roll_back_to_outer_binding() {
        let mut base = HashMap::new();
        base.insert("outer".to_owned(), "Point".to_owned());
        base.insert("keep".to_owned(), "Ring4".to_owned());
        let mut scope = ScopedMap::from_map(base);

        let if_mark = scope.mark();
        scope.insert("outer".to_owned(), "Line".to_owned());
        scope.insert("branch".to_owned(), "Cell".to_owned());
        assert_eq!(scope.get("outer").map(String::as_str), Some("Line"));
        assert_eq!(scope.get("branch").map(String::as_str), Some("Cell"));

        let for_mark = scope.mark();
        scope.remove("outer");
        scope.insert("loop_var".to_owned(), "Grid".to_owned());
        assert_eq!(scope.get("outer"), None);
        assert_eq!(scope.get("loop_var").map(String::as_str), Some("Grid"));

        let with_mark = scope.mark();
        scope.insert("outer".to_owned(), "Inner".to_owned());
        scope.remove("keep");
        scope.remove("absent");
        assert_eq!(scope.get("outer").map(String::as_str), Some("Inner"));
        assert_eq!(scope.get("keep"), None);

        scope.rollback(with_mark);
        assert_eq!(scope.get("outer"), None);
        assert_eq!(scope.get("keep").map(String::as_str), Some("Ring4"));

        scope.rollback(for_mark);
        assert_eq!(scope.get("outer").map(String::as_str), Some("Line"));
        assert_eq!(scope.get("loop_var"), None);

        scope.rollback(if_mark);
        assert_eq!(scope.get("outer").map(String::as_str), Some("Point"));
        assert_eq!(scope.get("branch"), None);
        assert_eq!(scope.get("keep").map(String::as_str), Some("Ring4"));
        assert_eq!(scope.mark(), 0);
    }
}

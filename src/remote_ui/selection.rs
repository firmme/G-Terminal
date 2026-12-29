//! Selection belongs to one listing and is reset on navigation.
use std::collections::BTreeSet;

pub(super) struct FileSelection<T: Ord> {
    keys: BTreeSet<T>,
    anchor: Option<T>,
}

impl<T: Ord> Default for FileSelection<T> {
    fn default() -> Self {
        Self {
            keys: BTreeSet::new(),
            anchor: None,
        }
    }
}

impl<T: Ord + Clone> FileSelection<T> {
    pub(super) fn contains(&self, key: &T) -> bool {
        self.keys.contains(key)
    }
    pub(super) fn len(&self) -> usize {
        self.keys.len()
    }
    pub(super) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        self.keys.iter()
    }
    pub(super) fn clear(&mut self) {
        self.keys.clear();
        self.anchor = None;
    }
    pub(super) fn all(&mut self, visible: impl IntoIterator<Item = T>) {
        self.keys = visible.into_iter().collect();
        self.anchor = None;
    }
    pub(super) fn context(&mut self, key: T) {
        if !self.contains(&key) {
            self.clear();
            self.keys.insert(key.clone());
            self.anchor = Some(key);
        }
    }
    pub(super) fn click(
        &mut self,
        key: T,
        toggle: bool,
        range: bool,
        visible: impl IntoIterator<Item = T>,
    ) {
        if range && let Some(anchor) = &self.anchor {
            let rows: Vec<T> = visible.into_iter().collect();
            if let (Some(a), Some(b)) = (
                rows.iter().position(|x| x == anchor),
                rows.iter().position(|x| x == &key),
            ) {
                if !toggle {
                    self.keys.clear();
                }
                self.keys.extend(rows[a.min(b)..=a.max(b)].iter().cloned());
                return;
            }
        }
        if toggle {
            if !self.keys.remove(&key) {
                self.keys.insert(key.clone());
            }
        } else {
            self.keys.clear();
            self.keys.insert(key.clone());
        }
        self.anchor = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_click_range_toggle_context_and_all() {
        let rows = ["z", "a", "m", "b"];
        let mut s = FileSelection::default();
        s.click("a", false, false, rows);
        s.click("b", false, true, rows);
        assert_eq!(s.len(), 3);
        assert!(s.contains(&"a") && s.contains(&"m") && s.contains(&"b"));
        s.context("m");
        assert_eq!(s.len(), 3);
        s.click("m", true, false, rows);
        assert!(!s.contains(&"m"));
        s.context("z");
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), ["z"]);
        s.all(rows);
        assert_eq!(s.len(), 4);
        s.clear();
        assert!(s.is_empty());
    }
    #[test]
    fn range_uses_current_visible_order_and_missing_anchor_falls_back() {
        let mut s = FileSelection::default();
        s.click("a", false, false, ["a", "b", "c"]);
        s.click("c", true, true, ["c", "hidden", "a"]);
        assert_eq!(s.len(), 3);
        s.click("b", false, true, ["b"]);
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), ["b"]);
    }
}

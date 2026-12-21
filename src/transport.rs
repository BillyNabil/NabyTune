//! Order by stable song identifiers. Reordering the list must not point
//! Play Next or the history buttons at different recordings.
use std::collections::HashSet;

#[derive(Default)]
pub struct Order {
    manual: Vec<String>,
    past: Vec<String>,
    forward: Vec<String>,
    heard: HashSet<String>,
    last: Option<String>,
    going_back: bool,
}

impl Order {
    pub fn pin(&mut self, id: &str) {
        self.manual.retain(|s| s != id);
        self.manual.push(id.to_owned());
    }
    pub fn remove(&mut self, id: &str) {
        self.manual.retain(|s| s != id);
        self.forward.retain(|s| s != id);
        self.past.retain(|s| s != id);
        self.heard.remove(id);
    }
    pub fn started(&mut self, id: &str) {
        self.manual.retain(|s| s != id);
        if self.last.as_deref() == Some(id) {
            self.going_back = false;
            return;
        }
        if let Some(previous) = self.last.replace(id.to_owned()) {
            if self.going_back {
                self.forward.push(previous);
            } else {
                self.past.push(previous);
                if self.past.len() > 1000 {
                    self.past.drain(..200);
                }
                if self.forward.last().is_some_and(|s| s == id) {
                    self.forward.pop();
                } else {
                    self.forward.clear();
                }
            }
        }
        self.going_back = false;
        self.heard.insert(id.to_owned());
    }
    pub fn previous(&mut self, ids: &[&str], current: usize) -> Option<usize> {
        while let Some(id) = self.past.pop() {
            if let Some(i) = ids.iter().position(|s| **s == id).filter(|i| *i != current) {
                self.going_back = true;
                return Some(i);
            }
        }
        None
    }
    pub fn next(&mut self, ids: &[&str], current: usize, random: usize) -> Option<usize> {
        if ids.len() < 2 || current >= ids.len() {
            return None;
        }
        for priority in [&mut self.manual, &mut self.forward] {
            while let Some(id) = priority.last() {
                if let Some(i) = ids.iter().position(|s| *s == id).filter(|i| *i != current) {
                    return Some(i);
                }
                priority.pop();
            }
        }
        let mut choices = ids
            .iter()
            .enumerate()
            .filter(|(i, id)| *i != current && !self.heard.contains(**id))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if choices.is_empty() {
            self.heard.clear();
            self.heard.insert(ids[current].to_owned());
            choices.extend((0..ids.len()).filter(|i| *i != current));
        }
        Some(choices[random % choices.len()])
    }
}

/// Reset the old index only after finding its source row. Never apply
/// another recording's saved timestamp to a neighbouring entry.
pub fn restore_index<T>(rows: impl IntoIterator<Item = Option<T>>, selected: usize) -> Option<(Vec<T>, usize)> {
    let mut items = Vec::new();
    let mut index = None;
    for (raw, item) in rows.into_iter().enumerate() {
        if let Some(item) = item {
            if raw == selected {
                index = Some(items.len());
            }
            items.push(item);
        }
    }
    Some((items, index?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_before_shuffle_and_back_uses_history() {
        let ids = ["A", "B", "C", "D"];
        let mut o = Order::default();
        o.started("A");
        o.pin("B");
        o.pin("C");
        assert_eq!(o.next(&ids, 0, 1), Some(2));
        o.started("C");
        assert_eq!(o.next(&ids, 2, 2), Some(1));
        o.started("B");
        assert_eq!(o.previous(&ids, 1), Some(2));
        o.started("C");
        assert_eq!(o.previous(&ids, 2), Some(0));
        o.started("A");
        assert_eq!(o.next(&ids, 0, 0), Some(2));
        o.started("C");
        assert_eq!(o.next(&ids, 2, 0), Some(1));
        o.started("B");
        assert_eq!(o.next(&ids, 1, 0), Some(3));
    }
    #[test]
    fn removed_pins_and_deleted_history_are_skipped() {
        let mut o = Order::default();
        o.started("A");
        o.started("C");
        o.pin("X");
        o.remove("X");
        assert_eq!(o.next(&["C", "D"], 0, 0), Some(1));
        assert_eq!(o.previous(&["C", "D"], 0), None);
        assert_eq!(o.next(&["C"], 0, 0), None);
    }
    #[test]
    fn session_preserves_duplicate_identity_and_bad_rows() {
        let rows = [None, Some("B"), Some("C"), Some("B")];
        assert_eq!(restore_index(rows, 1).unwrap(), (vec!["B", "C", "B"], 0));
        assert_eq!(restore_index(rows, 3).unwrap().1, 2);
        assert!(restore_index(rows, 0).is_none());
    }
}

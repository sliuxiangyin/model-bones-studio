use std::collections::VecDeque;

const LIMIT: usize = 100;

pub(super) struct History<T> {
    past: VecDeque<T>,
    future: Vec<T>,
}

impl<T> History<T> {
    pub(super) fn new() -> Self {
        Self {
            past: VecDeque::new(),
            future: Vec::new(),
        }
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub(super) fn push(&mut self, previous: T) {
        if self.past.len() == LIMIT {
            self.past.pop_front();
        }
        self.past.push_back(previous);
        self.future.clear();
    }

    /// Return the displaced state so the caller can invalidate body-dependent tools.
    pub(super) fn step(&mut self, current: &mut T, redo: bool) -> Option<&T> {
        if redo {
            let next = self.future.pop()?;
            self.past.push_back(std::mem::replace(current, next));
            self.past.back()
        } else {
            let previous = self.past.pop_back()?;
            self.future.push(std::mem::replace(current, previous));
            self.future.last()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rolling_limit_and_redo_order() {
        let mut h = History::new();
        for i in 0..105 {
            h.push(i);
        }
        let mut current = 105;
        for i in (5..105).rev() {
            assert_eq!(h.step(&mut current, false), Some(&(i + 1)));
            assert_eq!(current, i);
        }
        assert!(!h.can_undo());
        assert!(!h.step(&mut current, false).is_some());
        for i in 6..=105 {
            assert_eq!(h.step(&mut current, true), Some(&(i - 1)));
            assert_eq!(current, i);
        }
        assert!(!h.step(&mut current, true).is_some());
    }
    #[test]
    fn new_edit_discards_redo() {
        let mut h = History::new();
        let mut current = 2;
        h.push(1);
        assert!(h.step(&mut current, false).is_some());
        h.push(current);
        current = 3;
        assert!(!h.step(&mut current, true).is_some());
        assert_eq!(current, 3);
        assert!(h.step(&mut current, false).is_some());
        assert_eq!(current, 1);
    }
}

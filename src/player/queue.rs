use rand::seq::SliceRandom;

use crate::config::Repeat;

#[derive(Default, Clone)]
pub struct Queue {
    pub items: Vec<i64>,
    pub index: Option<usize>,
    original: Option<Vec<i64>>,
}

impl Queue {
    pub fn current(&self) -> Option<i64> {
        self.index.and_then(|i| self.items.get(i).copied())
    }

    pub fn set(&mut self, items: Vec<i64>, start: Option<usize>, shuffle: bool) {
        self.items = items;
        self.original = None;
        self.index = if self.items.is_empty() {
            None
        } else {
            Some(start.unwrap_or(0).min(self.items.len() - 1))
        };
        if shuffle {
            if start.is_none() {
                self.original = Some(self.items.clone());
                self.items.shuffle(&mut rand::rng());
                self.index = if self.items.is_empty() { None } else { Some(0) };
            } else {
                self.shuffle();
            }
        }
    }

    pub fn shuffle(&mut self) {
        let Some(i) = self.index else {
            self.original = Some(self.items.clone());
            self.items.shuffle(&mut rand::rng());
            return;
        };
        self.original = Some(self.items.clone());
        let current = self.items.remove(i);
        self.items.shuffle(&mut rand::rng());
        self.items.insert(0, current);
        self.index = Some(0);
    }

    pub fn unshuffle(&mut self) {
        let Some(orig) = self.original.take() else {
            return;
        };
        let current = self.current();
        let mut restored: Vec<i64> = orig.into_iter().filter(|id| self.items.contains(id)).collect();
        for id in &self.items {
            if !restored.contains(id) {
                restored.push(*id);
            }
        }
        self.items = restored;
        self.index = current.and_then(|c| self.items.iter().position(|x| *x == c));
    }

    pub fn next_index(&self, repeat: Repeat, manual: bool) -> Option<usize> {
        let i = self.index?;
        if repeat == Repeat::One && !manual {
            return Some(i);
        }
        if i + 1 < self.items.len() {
            Some(i + 1)
        } else if repeat != Repeat::Off && !self.items.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    pub fn prev_index(&self, repeat: Repeat) -> Option<usize> {
        let i = self.index?;
        if i > 0 {
            Some(i - 1)
        } else if repeat == Repeat::All && !self.items.is_empty() {
            Some(self.items.len() - 1)
        } else {
            Some(0)
        }
    }

    pub fn play_next(&mut self, ids: &[i64]) {
        let at = self.index.map(|i| i + 1).unwrap_or(self.items.len());
        for (k, id) in ids.iter().enumerate() {
            self.items.insert(at + k, *id);
        }
        if let Some(o) = self.original.as_mut() {
            o.extend_from_slice(ids);
        }
        if self.index.is_none() && !self.items.is_empty() {
            self.index = Some(0);
        }
    }

    pub fn add(&mut self, ids: &[i64]) {
        self.items.extend_from_slice(ids);
        if let Some(o) = self.original.as_mut() {
            o.extend_from_slice(ids);
        }
    }

    pub fn remove_at(&mut self, pos: usize) {
        if pos >= self.items.len() {
            return;
        }
        self.items.remove(pos);
        if let Some(i) = self.index {
            if pos < i {
                self.index = Some(i - 1);
            } else if pos == i {
                self.index = if self.items.is_empty() {
                    None
                } else {
                    Some(i.min(self.items.len() - 1))
                };
            }
        }
    }

    pub fn remove_id(&mut self, id: i64) {
        while let Some(pos) = self.items.iter().position(|x| *x == id) {
            self.remove_at(pos);
        }
        if let Some(o) = self.original.as_mut() {
            o.retain(|x| *x != id);
        }
    }

    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        let id = self.items.remove(from);
        self.items.insert(to, id);
        if let Some(i) = self.index {
            self.index = Some(if i == from {
                to
            } else if from < i && to >= i {
                i - 1
            } else if from > i && to <= i {
                i + 1
            } else {
                i
            });
        }
    }

    pub fn clear_upcoming(&mut self) {
        match self.index {
            Some(i) => {
                let cur = self.items[i];
                self.items = vec![cur];
                self.index = Some(0);
            }
            None => self.items.clear(),
        }
        self.original = None;
    }

    pub fn upcoming(&self) -> Vec<(usize, i64)> {
        let start = self.index.map(|i| i + 1).unwrap_or(0);
        self.items
            .iter()
            .enumerate()
            .skip(start)
            .map(|(i, id)| (i, *id))
            .collect()
    }
}

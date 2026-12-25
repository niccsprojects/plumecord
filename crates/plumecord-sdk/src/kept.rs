use std::collections::{HashMap, VecDeque};

#[derive(Debug)]
pub struct Kept<T> {
    pub all: HashMap<u64, T>,
    order: VecDeque<u64>,
    most: usize,
}

impl<T> Kept<T> {
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            all: HashMap::new(),
            order: VecDeque::new(),
            most,
        }
    }

    pub fn insert(&mut self, id: u64, value: T) -> Option<T> {
        if self.all.insert(id, value).is_some() {
            return None;
        }
        self.order.push_back(id);
        if self.order.len() <= self.most {
            return None;
        }
        self.order
            .pop_front()
            .and_then(|oldest| self.all.remove(&oldest))
    }

    pub fn remove(&mut self, id: u64) -> Option<T> {
        let value = self.all.remove(&id)?;
        self.order.retain(|&other| other != id);
        Some(value)
    }

    pub fn oldest_first(&self) -> impl Iterator<Item = &T> {
        self.order.iter().filter_map(|id| self.all.get(id))
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.all.clear();
    }
}

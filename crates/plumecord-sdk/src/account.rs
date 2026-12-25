pub struct AccountScope<S> {
    states: Vec<(u64, S)>,
}

impl<S: Default> Default for AccountScope<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Default> AccountScope<S> {
    #[must_use]
    pub const fn new() -> Self {
        Self { states: Vec::new() }
    }

    pub fn with_front<R>(
        &mut self,
        front: Option<u64>,
        work: impl FnOnce(u64, &mut S) -> R,
    ) -> Option<R> {
        let user = front?;
        let index = self
            .states
            .iter()
            .position(|(owner, _)| *owner == user)
            .unwrap_or_else(|| {
                self.states.push((user, S::default()));
                self.states.len() - 1
            });
        Some(work(user, &mut self.states[index].1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    Front(u64),
    Unknown,
}

impl From<Option<u64>> for Account {
    fn from(user: Option<u64>) -> Self {
        user.map_or(Self::Unknown, Self::Front)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoFrontAccount;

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
        account: Account,
        work: impl FnOnce(u64, &mut S) -> R,
    ) -> Result<R, NoFrontAccount> {
        let Account::Front(user) = account else {
            return Err(NoFrontAccount);
        };
        let index = self
            .states
            .iter()
            .position(|(owner, _)| *owner == user)
            .unwrap_or_else(|| {
                self.states.push((user, S::default()));
                self.states.len() - 1
            });
        Ok(work(user, &mut self.states[index].1))
    }

    pub fn forget(&mut self, user: u64) {
        self.states.retain(|(owner, _)| *owner != user);
    }
}

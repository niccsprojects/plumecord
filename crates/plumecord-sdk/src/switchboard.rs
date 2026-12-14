use crate::status::Status;
use crate::toggle::{ToggleSet, Unavailable};

pub struct Switchboard<T: ToggleSet, H> {
    slots: Vec<Option<H>>,
    toggles: std::marker::PhantomData<T>,
}

impl<T: ToggleSet, H> Default for Switchboard<T, H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: ToggleSet, H> Switchboard<T, H> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            slots: T::ALL.iter().map(|_| None).collect(),
            toggles: std::marker::PhantomData,
        }
    }

    pub fn sync(
        &mut self,
        wanted: impl Fn(T) -> bool,
        mut enable: impl FnMut(T) -> Result<H, Unavailable>,
    ) -> Status {
        let mut status = Status::default();
        for (slot, &toggle) in self.slots.iter_mut().zip(T::ALL) {
            if !wanted(toggle) {
                *slot = None;
            } else if slot.is_none() {
                match enable(toggle) {
                    Ok(handle) => *slot = Some(handle),
                    Err(Unavailable(reason)) => status.unavailable.push((toggle.id(), reason)),
                }
            }
        }
        status
    }

    #[must_use]
    pub fn is_on(&self, toggle: T) -> bool {
        self.held(toggle).is_some()
    }

    #[must_use]
    pub fn held(&self, toggle: T) -> Option<&H> {
        let index = T::ALL.iter().position(|&candidate| candidate == toggle)?;
        self.slots[index].as_ref()
    }
}

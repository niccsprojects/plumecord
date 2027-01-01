use std::collections::HashMap;

const MOST: usize = 1_000;
const BEFORE: usize = 50;

#[derive(Debug, Default)]
struct Channel {
    read: u64,
    seen_since: u64,
    newest: u64,
    seen: Vec<u64>,
    gap: bool,
}

impl Channel {
    fn unread(&self) -> usize {
        self.seen.len() - self.seen.partition_point(|&id| id <= self.read)
    }

    fn trim(&mut self) {
        let old = (self.seen.len() - self.unread()).saturating_sub(BEFORE);
        let gone = old.max(self.seen.len().saturating_sub(MOST));
        if let Some(last) = self.seen.drain(..gone).next_back() {
            self.seen_since = self.seen_since.max(last);
        }
    }
}

#[derive(Debug, Default)]
pub struct Tally {
    channels: HashMap<u64, Channel>,
}

impl Tally {
    pub fn arrived(&mut self, channel: u64, message: u64, counts: bool) {
        let channel = self.channels.entry(channel).or_insert_with(|| Channel {
            seen_since: message.saturating_sub(1),
            ..Channel::default()
        });
        if std::mem::take(&mut channel.gap) && channel.newest < message {
            channel.seen_since = channel.seen_since.max(message.saturating_sub(1));
        }
        channel.newest = channel.newest.max(message);
        if counts && let Err(at) = channel.seen.binary_search(&message) {
            channel.seen.insert(at, message);
            channel.trim();
        }
    }

    pub fn signed_in_again(&mut self) {
        for channel in self.channels.values_mut() {
            channel.gap = true;
        }
    }

    pub fn deleted(&mut self, channel: u64, message: u64) -> bool {
        self.channels.get_mut(&channel).is_some_and(|channel| {
            let at = channel.seen.binary_search(&message);
            at.is_ok_and(|at| channel.seen.remove(at) > channel.read)
        })
    }

    pub fn read(&mut self, channel: u64, up_to: u64) {
        let channel = self.channels.entry(channel).or_insert_with(|| Channel {
            seen_since: up_to,
            ..Channel::default()
        });
        channel.read = up_to;
        channel.gap &= up_to < channel.newest;
        channel.newest = channel.newest.max(up_to);
        channel.trim();
    }

    pub fn read_further(&mut self, channel: u64, up_to: u64) {
        if self
            .channels
            .get(&channel)
            .is_none_or(|channel| channel.read < up_to)
        {
            self.read(channel, up_to);
        }
    }

    pub fn newest_is(&mut self, channel: u64, message: u64) {
        if let Some(channel) = self.channels.get_mut(&channel) {
            channel.gap = false;
            if channel.newest < message {
                channel.newest = message;
                channel.seen_since = message;
            }
        }
    }

    pub fn told(&mut self, channel: u64, read: u64, newest: u64) {
        self.read_further(channel, read);
        self.newest_is(channel, newest);
    }

    pub fn label(&self, channel: u64, most: usize) -> Option<String> {
        let channel = self.channels.get(&channel)?;
        let unread = channel.unread();
        if unread == 0 {
            return None;
        }
        let whole = channel.read >= channel.seen_since && unread <= most;
        let more = if whole { "" } else { "+" };
        Some(format!("{}{more}", unread.min(most)))
    }
}

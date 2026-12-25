use crate::sunbird::plugin::host::now;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::rewrite::enqueue;
use crate::sunbird::plugin::storage;
use sunbird_sdk::Event;

use crate::ToJson;
use plumecord_sdk::written_at;

const ANSWERS: &str = "customCommandsAnswers";
const DAY: u64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Copy)]
pub struct Answer {
    pub id: u64,
    pub channel: u64,
    pub guild: Option<u64>,
}

impl Answer {
    fn parse(line: &str) -> Option<Self> {
        let mut ids = line.split(' ').map(str::parse);
        Some(Self {
            id: ids.next()?.ok()?,
            channel: ids.next()?.ok()?,
            guild: ids.next().and_then(Result::ok),
        })
    }

    fn line(self) -> String {
        let guild = self.guild.map_or_default(|guild| format!(" {guild}"));
        format!("{} {}{guild}", self.id, self.channel)
    }

    fn recent(self) -> bool {
        written_at(self.id) + DAY > now()
    }
}

fn noted() -> Vec<Answer> {
    storage::get(ANSWERS)
        .and_then(|saved| Json::parse(&saved)?.text())
        .unwrap_or_default()
        .lines()
        .filter_map(Answer::parse)
        .collect()
}

fn save(answers: &[Answer]) -> bool {
    let lines = answers
        .iter()
        .map(|answer| answer.line())
        .collect::<Vec<_>>();
    storage::set(ANSWERS, &lines.join("\n").to_json()).is_ok()
}

pub fn note(answer: Answer) -> bool {
    let mut answers = noted();
    answers.push(answer);
    save(&answers)
}

fn take_down(answers: &[Answer]) {
    for Answer { id, channel, guild } in answers {
        let guild = guild.map_or_default(|guild| format!(",\"guild_id\":\"{guild}\""));
        let _ = enqueue(
            Event::MessageDelete.name(),
            &format!("{{\"id\":\"{id}\",\"channel_id\":\"{channel}\"{guild}}}"),
        );
    }
}

pub fn clear_old() {
    let answers = noted();
    if answers.is_empty() {
        return;
    }
    take_down(&answers);
    let recent = answers
        .into_iter()
        .filter(|answer| answer.recent())
        .collect::<Vec<_>>();
    save(&recent);
}

pub fn clear_all() {
    let answers = noted();
    if !answers.is_empty() {
        take_down(&answers);
        save(&[]);
    }
}

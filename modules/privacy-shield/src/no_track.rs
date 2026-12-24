use crate::blocklog::Kind;
use crate::exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use crate::sunbird::plugin::discord::{Endpoint, Interceptor, Method, Pattern, Request, Route};
use crate::sunbird::plugin::discord_write::intercept_requests;
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::json::Value as Json;
use crate::sunbird::plugin::settings::Spec;
use crate::{Hook, blocked, spec, switch, switch_kind};

const SCIENCE: &str = "science";
const METRICS: &str = "metrics";
const BADGES: &str = "allowBadgeTracking";
const GAME_EVENTS: [&str; 2] = ["launch_game", "running_game_heartbeat"];
const STREAM_EVENTS: [&str; 3] = [
    "media_session_joined",
    "video_stream_started",
    "video_stream_ended",
];

pub fn settings() -> Vec<Spec> {
    vec![
        spec(
            SCIENCE,
            "Block analytics events",
            "Discord's reports on how you use the app",
            switch_kind(true),
        ),
        spec(
            BADGES,
            "Keep badge progress",
            "Still sends the reports on games you play and your streams, which some badges count",
            switch_kind(true),
        ),
        spec(
            METRICS,
            "Block performance reports",
            "Speed and error counts, not crash reports",
            switch_kind(true),
        ),
    ]
}

pub fn hooks() -> Vec<Interceptor> {
    [(Hook::Science, "/science"), (Hook::Metrics, "/metrics/v2")]
        .into_iter()
        .map(|(hook, path)| {
            intercept_requests(
                hook.into(),
                &Route {
                    method: Some(Method::Post),
                    endpoint: Endpoint::Path(Pattern {
                        prefix: path.to_owned(),
                        suffix: None,
                    }),
                },
            )
        })
        .collect()
}

const fn method(method: Method) -> &'static str {
    match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
    }
}

fn counts_for_badges(event: &Json) -> bool {
    let Some(kind) = event.get("type").and_then(|kind| kind.text()) else {
        return false;
    };
    let property = |key: &str| event.get("properties")?.get(key)?.text();
    GAME_EVENTS.contains(&kind.as_str())
        || STREAM_EVENTS.contains(&kind.as_str())
            && property("context").as_deref() == Some("stream")
            && property("participant_type").as_deref() != Some("receiver")
}

fn badge_events(body: &Body) -> Option<(String, usize)> {
    let report = Json::parse(&body.text()?)?;
    let events = report.get("events")?.items();
    let kept = events
        .iter()
        .filter(|event| counts_for_badges(event))
        .map(Json::to_text)
        .collect::<Vec<_>>();
    let dropped = events.len() - kept.len();
    (!kept.is_empty() && report.set("events", &format!("[{}]", kept.join(","))))
        .then(|| (report.to_text(), dropped))
}

pub fn verdict(tag: Hook, request: &Request, body: &Body) -> RequestVerdict {
    let (key, kind) = match tag {
        Hook::Metrics => (METRICS, Kind::Metrics),
        _ => (SCIENCE, Kind::Analytics),
    };
    if !switch(key, true) {
        return RequestVerdict::Keep;
    }
    let badges = (kind == Kind::Analytics && switch(BADGES, true))
        .then(|| badge_events(body))
        .flatten();
    if matches!(badges, Some((_, 0))) {
        return RequestVerdict::Keep;
    }
    let path = request.path.split('?').next().unwrap_or_default();
    blocked(kind, &format!("{} {path}", method(request.method)));
    badges.map_or(RequestVerdict::Drop, |(report, _)| {
        RequestVerdict::Replace(report)
    })
}

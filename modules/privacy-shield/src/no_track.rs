use crate::blocklog::Kind;
use crate::exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use crate::sunbird::plugin::discord::{Endpoint, Interceptor, Method, Pattern, Request, Route};
use crate::sunbird::plugin::discord_write::intercept_requests;
use crate::sunbird::plugin::settings::Spec;
use crate::{Hook, blocked, spec, switch, switch_kind};

const SCIENCE: &str = "science";
const METRICS: &str = "metrics";

pub fn settings() -> Vec<Spec> {
    vec![
        spec(
            SCIENCE,
            "Block analytics events",
            "POST /science, Discord's batched usage events, while Block Discord analytics is on",
            switch_kind(true),
        ),
        spec(
            METRICS,
            "Block client metrics",
            "POST /metrics/v2, performance and error counters, while Block Discord analytics is on",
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

pub fn verdict(tag: Hook, request: &Request) -> RequestVerdict {
    let (key, kind) = match tag {
        Hook::Metrics => (METRICS, Kind::Metrics),
        _ => (SCIENCE, Kind::Analytics),
    };
    if !switch(key, true) {
        return RequestVerdict::Keep;
    }
    let path = request.path.split('?').next().unwrap_or_default();
    blocked(kind, &format!("{} {path}", method(request.method)));
    RequestVerdict::Drop
}

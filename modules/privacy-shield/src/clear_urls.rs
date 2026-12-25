use crate::blocklog::{Kind, link_note};
use crate::sunbird::plugin::discord::{Endpoint, Interceptor, Method, Pattern, Route};
use crate::sunbird::plugin::discord_write::intercept_requests;
use crate::sunbird::plugin::entities::Body;
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription};
use crate::sunbird::plugin::messages::{SendHook, hook_send};
use crate::sunbird::plugin::rewrite::{intercept, set_content};
use crate::{Hook, ToJson as _, blocked};
use plumecord_sdk::percent_decoded;
use sunbird_sdk::{Api, Event};

const EVERYWHERE: &[&str] = &[
    "utm_*",
    "ref_src",
    "ref_url",
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "igshid",
    "igsh",
    "mc_eid",
    "mc_cid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "oly_anon_id",
    "oly_enc_id",
    "vero_id",
    "wickedid",
    "__s",
];

const TWITTER: &[&str] = &[
    "twitter.com",
    "x.com",
    "fixupx.com",
    "fixvx.com",
    "fxtwitter.com",
    "vxtwitter.com",
];
const TIKTOK: &[&str] = &["tiktok.com", "tnktok.com", "vxtiktok.com", "tfxktok.com"];
const AMAZON: &[&str] = &["amazon.*"];

struct Site {
    domains: &'static [&'static str],
    params: &'static [&'static str],
}

const SITES: &[Site] = &[
    Site {
        domains: TWITTER,
        params: &["s", "t"],
    },
    Site {
        domains: TIKTOK,
        params: &["_r", "_t", "s", "t"],
    },
    Site {
        domains: &["youtube.com", "youtu.be"],
        params: &["feature", "pp", "si"],
    },
    Site {
        domains: &["spotify.com", "soundcloud.com"],
        params: &["si"],
    },
    Site {
        domains: AMAZON,
        params: &[
            "ref",
            "ref_*",
            "tag",
            "psc",
            "th",
            "content-id",
            "pd_rd_*",
            "pf_rd_*",
            "crid",
            "dib",
            "dib_tag",
            "sprefix",
            "qid",
            "sr",
            "linkCode",
            "linkId",
            "camp",
            "creative",
            "creativeASIN",
            "_encoding",
            "__mk_*",
            "ascsubtag",
            "social_share",
            "dchild",
            "rnid",
            "aaxitk",
            "hsa_cr_id",
            "colid",
            "coliid",
            "refRID",
            "spIA",
            "skipTwisterOG",
            "starsLeft",
        ],
    },
    Site {
        domains: &["reddit.com"],
        params: &["share_id", "rdt", "ref_campaign", "ref_source"],
    },
    Site {
        domains: &["instagram.com", "threads.net", "threads.com"],
        params: &["xmt", "slof"],
    },
    Site {
        domains: &["facebook.com", "fb.watch"],
        params: &[
            "mibextid",
            "__cft__*",
            "__tn__",
            "rdid",
            "share_url",
            "sfnsn",
        ],
    },
    Site {
        domains: &["google.*"],
        params: &[
            "ved", "ei", "sca_esv", "sca_upv", "sxsrf", "gs_*", "oq", "aqs", "sourceid", "ie",
            "rlz", "uact", "sclient", "bih", "biw", "client",
        ],
    },
    Site {
        domains: &["linkedin.com"],
        params: &[
            "trk",
            "trkInfo",
            "trackingId",
            "rcm",
            "lipi",
            "refId",
            "midToken",
            "midSig",
            "eid",
            "originalSubdomain",
        ],
    },
    Site {
        domains: &["ebay.*"],
        params: &[
            "_trkparms",
            "_trksid",
            "hash",
            "amdata",
            "mkcid",
            "mkevt",
            "mkrid",
            "campid",
            "customid",
            "toolid",
            "_from",
        ],
    },
    Site {
        domains: &["aliexpress.*", "aliexpress.us"],
        params: &[
            "spm",
            "scm",
            "aff_*",
            "algo_*",
            "pdp_*",
            "utparam",
            "gps-id",
            "pvid",
            "btsid",
            "sk",
            "gatewayAdapt",
        ],
    },
];

fn on(host: &str, domains: &[&str]) -> bool {
    domains.iter().any(|domain| {
        let Some(name) = domain.strip_suffix(".*") else {
            return host == *domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|rest| rest.ends_with('.'));
        };
        let labels = host.split('.').collect::<Vec<_>>();
        labels
            .iter()
            .rposition(|label| *label == name)
            .is_some_and(|at| {
                let tld = &labels[at + 1..];
                (1..=2).contains(&tld.len())
                    && tld.iter().all(|label| (2..=3).contains(&label.len()))
            })
    })
}

fn matches(pattern: &str, key: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(pattern == key, |prefix| key.starts_with(prefix))
}

fn tracker(key: &str, host: &str) -> bool {
    EVERYWHERE.iter().any(|pattern| matches(pattern, key))
        || SITES
            .iter()
            .filter(|site| on(host, site.domains))
            .any(|site| site.params.iter().any(|pattern| matches(pattern, key)))
}

fn post(host: &str, path: &str) -> bool {
    let id_after = |marker: &str| {
        path.split_once(marker)
            .is_some_and(|(_, id)| id.starts_with(|c: char| c.is_ascii_digit()))
    };
    (on(host, TWITTER) && id_after("/status/"))
        || (on(host, TIKTOK) && (id_after("/video/") || id_after("/photo/")))
}

fn clean(url: &str, notes: &mut Vec<String>) -> String {
    let (before, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let (base, query) = before
        .split_once('?')
        .map_or((before, None), |(base, query)| (base, Some(query)));
    let authority_at = base.find("//").map_or(base.len(), |start| start + 2);
    let path_at = base[authority_at..]
        .find('/')
        .map_or(base.len(), |at| authority_at + at);
    let (origin, path) = base.split_at(path_at);
    let host = origin[authority_at..]
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    let mut removed = Vec::new();
    let mut stripped = false;
    let path = if on(host, AMAZON) {
        path.split_once("/ref=").map_or(path, |(kept, _)| {
            stripped = true;
            removed.push("ref".to_owned());
            kept
        })
    } else {
        path
    };
    let post = post(host, path);
    let pairs = query.map_or_else(Vec::new, |query| query.split('&').collect());
    let mut kept = Vec::with_capacity(pairs.len());
    for pair in &pairs {
        if pair.is_empty() {
            continue;
        }
        let key = percent_decoded(pair.split('=').next().unwrap_or_default())
            .filter(|key| tracker(key, host));
        match key {
            Some(key) => {
                stripped = true;
                removed.push(key);
            }
            None if post => stripped = true,
            None => kept.push(*pair),
        }
    }
    if kept.len() == pairs.len() && path.len() + origin.len() == base.len() {
        return url.to_owned();
    }
    if stripped {
        let names = removed.iter().map(String::as_str).collect::<Vec<_>>();
        notes.push(link_note(host, &names));
    }
    let mut cleaned = format!("{origin}{path}");
    if !kept.is_empty() {
        cleaned.push('?');
        cleaned.push_str(&kept.join("&"));
    }
    cleaned.push_str(fragment);
    cleaned
}

fn may_track(text: &str) -> bool {
    text.contains('?') || text.contains("/ref=")
}

const fn stops(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'<' | b'>' | b'(' | b')' | b'`' | b'|')
}

fn link_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if !stops(bytes[at]) {
            at += 1;
            continue;
        }
        if bytes[at] != b'(' {
            break;
        }
        let inner = bytes[at + 1..]
            .iter()
            .position(|byte| stops(*byte))
            .map(|offset| at + 1 + offset);
        match inner {
            Some(close) if bytes[close] == b')' => at = close + 1,
            _ => break,
        }
    }
    at
}

fn trailing(link: &str, before: Option<char>) -> usize {
    let mark = before.filter(|before| matches!(before, '"' | '\'' | '*'));
    let mut rest = link;
    loop {
        if let Some(stripped) = rest.strip_suffix("**").or_else(|| rest.strip_suffix("~~")) {
            rest = stripped;
        } else if let Some(stripped) = rest.strip_suffix(['.', ',', '!', '?', ';', ':', ']']) {
            rest = stripped;
        } else if let Some(stripped) = mark.and_then(|mark| rest.strip_suffix(mark)) {
            rest = stripped;
        } else {
            return link.len() - rest.len();
        }
    }
}

fn clean_links(text: &str, notes: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let lower = rest.to_ascii_lowercase();
        let start = [lower.find("https://"), lower.find("http://")]
            .into_iter()
            .flatten()
            .min();
        let Some(start) = start else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..start]);
        let link = &rest[start..start + link_length(&rest[start..])];
        let (url, suffix) =
            link.split_at(link.len() - trailing(link, rest[..start].chars().next_back()));
        out.push_str(&clean(url, notes));
        out.push_str(suffix);
        rest = &rest[start + link.len()..];
    }
}

pub fn hooks() -> Result<([Subscription; 2], SendHook, [Interceptor; 2]), String> {
    let all = Filter::default();
    let create = intercept(Hook::Links.into(), Event::MessageCreate.name(), all)?;
    let update = intercept(Hook::Links.into(), Event::MessageUpdate.name(), all)?;
    let edits = intercept_requests(
        Hook::LinkEdit.into(),
        &Route {
            method: Some(Method::Patch),
            endpoint: Api::Message.into(),
        },
    );
    let posts = intercept_requests(
        Hook::LinkPost.into(),
        &Route {
            method: Some(Method::Post),
            endpoint: Endpoint::Path(Pattern {
                prefix: "/channels/".to_owned(),
                suffix: Some("/threads".to_owned()),
            }),
        },
    );
    let send = hook_send(Hook::Links.into());
    Ok(([create, update], send, [edits, posts]))
}

fn cleaned(text: &str) -> Option<(String, Vec<String>)> {
    if !may_track(text) {
        return None;
    }
    let mut notes = Vec::new();
    let cleaned = clean_links(text, &mut notes);
    (cleaned != text).then_some((cleaned, notes))
}

fn note_all(kind: Kind, notes: &[String]) {
    for note in notes {
        blocked(kind, note);
    }
}

pub fn outgoing(text: &str) -> Option<String> {
    let (cleaned, notes) = cleaned(text)?;
    note_all(Kind::LinkSent, &notes);
    Some(cleaned)
}

pub fn edited(body: &Body) {
    for message in body.messages() {
        if let Some(content) = message.content()
            && let Some((cleaned, notes)) = cleaned(&content)
            && message.set_content(&cleaned).is_ok()
        {
            note_all(Kind::LinkSent, &notes);
        }
    }
}

pub fn posted(body: &Body) {
    if let Some(message) = body.json().and_then(|post| post.get("message"))
        && let Some(content) = message.get("content").and_then(|content| content.text())
        && let Some((cleaned, notes)) = cleaned(&content)
        && message.set("content", &cleaned.to_json())
    {
        note_all(Kind::LinkSent, &notes);
    }
}

pub fn rewrite(payload: &Payload) {
    if let Some(content) = payload.content()
        && let Some((cleaned, notes)) = cleaned(&content)
        && set_content(payload, &cleaned).is_ok()
    {
        note_all(Kind::LinkReceived, &notes);
    }
}

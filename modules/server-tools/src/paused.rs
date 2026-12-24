use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use sunbird_sdk::Decoration;

use crate::Hook;
use crate::sunbird::plugin::gateway::{Filter, Payload, Subscription, subscribe};
use crate::sunbird::plugin::host::{current_user, now};
use crate::sunbird::plugin::log::{Level, write};
use crate::sunbird::plugin::stores::{Cell as Field, sql};
use crate::sunbird::plugin::ui::{Decorator, Glyph, GlyphArt, Piece, Rendered, decorate};

const PAUSED: &str = "INVITES_DISABLED";
const COLOR: u32 = 0xFF84_858D;
const ENDS: &str = "SELECT CAST(strftime('%s', ?1) AS INTEGER)";
const PAUSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zM8 7h3v10H8zM13 7h3v10h-3z"/></svg>"#;
const NO_TOOLTIP: &str = "the tooltip in the server list was not found in this Discord version";

const SERVERS: &str = "SELECT CAST(k AS INTEGER), \
    EXISTS (SELECT 1 FROM json_each(g, '$.properties.features') WHERE value = 'INVITES_DISABLED'), \
    CAST(strftime('%s', json_extract(g, '$.properties.incidents_data.invites_disabled_until')) AS INTEGER) \
    FROM (SELECT k, CAST(v AS TEXT) AS g FROM guilds) server \
    WHERE json_extract(g, '$.properties.owner_id') IS NOT ?2 \
    AND NOT EXISTS (SELECT 1 FROM json_each(g, '$.roles') role \
        WHERE (CAST(json_extract(role.value, '$.permissions') AS INTEGER) & 40) != 0 \
        AND (json_extract(role.value, '$.id') = ltrim(server.k, '0') \
            OR json_extract(role.value, '$.id') IN (SELECT mine.value FROM members m, \
                json_each(CAST(m.v AS TEXT), '$.roles') mine WHERE m.k = server.k || ':' || ?1)))";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pause {
    always: bool,
    until: u64,
}

pub struct Hooks {
    tooltip: Decorator,
    _update: Option<Subscription>,
}

thread_local! {
    static SERVERS_HERE: RefCell<HashMap<u64, Pause>> = RefCell::new(HashMap::new());
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

pub fn hooks() -> Result<Hooks, String> {
    let tooltip = decorate(
        Hook::PausedTooltip.into(),
        Decoration::ServerTooltip.name(),
        1,
    )
    .map_err(|_| NO_TOOLTIP.to_owned())?;
    let all = Filter {
        channel: None,
        guild: None,
        author: None,
    };
    let update = subscribe(Hook::PausedUpdate.into(), "GUILD_UPDATE", all)
        .inspect_err(|err| {
            write(
                Level::Warn,
                &format!(
                    "paused invites: changes show after a restart ({})",
                    err.name()
                ),
            );
        })
        .ok();
    Ok(Hooks {
        tooltip,
        _update: update,
    })
}

pub fn forget() {
    ASKED.set(ASKED.get().wrapping_add(1));
    SERVERS_HERE.with_borrow_mut(HashMap::clear);
}

impl Hooks {
    pub fn redraw(&self, guild: Option<u64>) {
        self.tooltip.invalidate(guild);
    }
}

pub async fn load() -> bool {
    forget();
    let asked = ASKED.get();
    let Some(user) = current_user() else {
        return false;
    };
    let found = match sql(
        SERVERS.to_owned(),
        vec![format!("{user:020}"), user.to_string()],
    )
    .await
    {
        Ok(found) => found,
        Err(reason) => {
            write(Level::Warn, &format!("paused invites: {reason}"));
            return false;
        }
    };
    if ASKED.get() != asked {
        return false;
    }
    let servers = found.rows.iter().filter_map(|row| {
        let [Field::Integer(id), Field::Integer(always), until] = row.as_slice() else {
            return None;
        };
        let pause = Pause {
            always: *always != 0,
            until: end(until),
        };
        Some((u64::try_from(*id).ok()?, pause))
    });
    SERVERS_HERE.set(servers.collect());
    true
}

fn end(field: &Field) -> u64 {
    match field {
        Field::Integer(seconds) => u64::try_from(*seconds).unwrap_or_default() * 1000,
        _ => 0,
    }
}

async fn read_end(stamp: String) -> u64 {
    sql(ENDS.to_owned(), vec![stamp])
        .await
        .ok()
        .and_then(|found| found.rows.first()?.first().map(end))
        .unwrap_or_default()
}

pub async fn updated(payload: &Payload) -> Option<u64> {
    let json = payload.json();
    let guild = json.get("id")?.text()?.parse().ok()?;
    let always = json
        .get("features")?
        .items()
        .iter()
        .any(|feature| feature.text().as_deref() == Some(PAUSED));
    let stamp = json
        .get("incidents_data")
        .and_then(|data| data.get("invites_disabled_until")?.text());
    let until = match stamp {
        Some(stamp) => read_end(stamp).await,
        None => 0,
    };
    SERVERS_HERE.with_borrow_mut(|servers| {
        let pause = servers.get_mut(&guild)?;
        let new = Pause { always, until };
        (std::mem::replace(pause, new) != new).then_some(guild)
    })
}

pub fn render(guild: u64) -> Option<Rendered> {
    let paused = SERVERS_HERE.with_borrow(|servers| {
        servers
            .get(&guild)
            .is_some_and(|pause| pause.always || pause.until > now())
    });
    paused.then(|| Rendered {
        pieces: vec![
            Piece {
                text: String::new(),
                color: None,
                icons: vec![Glyph {
                    art: GlyphArt::Svg(PAUSE.to_owned()),
                    color: Some(COLOR),
                    uri: None,
                }],
            },
            Piece {
                text: "Invites paused for this server".to_owned(),
                color: Some(COLOR),
                icons: Vec::new(),
            },
        ],
        tint: None,
    })
}

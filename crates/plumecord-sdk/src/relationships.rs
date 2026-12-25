use std::collections::{BTreeMap, BTreeSet};

const BLOCKED: u64 = 2;

pub const RELATIONSHIPS: &str = "SELECT r.k, \
    json_extract(CAST(r.v AS TEXT), '$.type'), \
    json_extract(CAST(r.v AS TEXT), '$.user_ignored'), \
    json_extract(CAST(u.v AS TEXT), '$.username'), \
    json_extract(CAST(u.v AS TEXT), '$.discriminator') \
    FROM relationships r LEFT JOIN users u ON u.k = r.k ORDER BY r.k";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relationship {
    pub user: u64,
    pub kind: u64,
    pub ignored: bool,
    pub username: Option<String>,
    pub discriminator: Option<String>,
}

impl Relationship {
    #[must_use]
    pub const fn blocked(&self) -> bool {
        self.kind == BLOCKED
    }
}

#[derive(Debug, Default)]
pub struct Relationships {
    account: Option<u64>,
    stored: BTreeMap<u64, Relationship>,
    changed: BTreeMap<u64, Option<Relationship>>,
}

impl Relationships {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            account: None,
            stored: BTreeMap::new(),
            changed: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn knows(&self, account: Option<u64>) -> bool {
        account.is_some() && self.account == account
    }

    pub fn store(&mut self, account: u64, list: impl IntoIterator<Item = Relationship>) {
        if self.account.is_some_and(|known| known != account) {
            self.changed.clear();
        }
        self.account = Some(account);
        self.stored = list.into_iter().map(|one| (one.user, one)).collect();
    }

    pub fn signed_in(&mut self, account: u64, list: impl IntoIterator<Item = Relationship>) {
        self.changed.clear();
        self.store(account, list);
    }

    pub fn change(&mut self, relationship: Relationship) {
        self.changed.insert(relationship.user, Some(relationship));
    }

    pub fn remove(&mut self, user: u64) {
        self.changed.insert(user, None);
    }

    #[must_use]
    pub fn get(&self, user: u64) -> Option<&Relationship> {
        self.changed
            .get(&user)
            .map_or_else(|| self.stored.get(&user), Option::as_ref)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Relationship> {
        self.stored
            .keys()
            .chain(self.changed.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|&user| self.get(user))
    }
}

#[macro_export]
macro_rules! relationships {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod relationships {
            use std::cell::{Cell, RefCell};
            use std::thread::LocalKey;

            use $crate::{RELATIONSHIPS, Relationship, Relationships};

            use $($host)+::gateway::{
                Filter, GatewayError, Payload, Subscription, subscribe,
            };
            use $($host)+::host::{current_user, sleep};
            use $($host)+::json::Value;
            use $($host)+::stores::{Cell as Field, sql};

            const READY: &str = "READY";
            const REMOVED: &str = "RELATIONSHIP_REMOVE";
            const CHANGED: [&str; 2] = ["RELATIONSHIP_ADD", "RELATIONSHIP_UPDATE"];

            pub type Known = LocalKey<RefCell<Relationships>>;

            pub async fn stored() -> Result<Vec<Relationship>, String> {
                let found = sql(RELATIONSHIPS.to_owned(), Vec::new()).await?;
                Ok(found.rows.iter().filter_map(|row| from_row(row)).collect())
            }

            pub async fn load(known: &'static Known) -> Result<(), String> {
                let Some(account) = current_user() else {
                    return Err("no account is in front".to_owned());
                };
                let list = stored().await?;
                if current_user() != Some(account) {
                    return Err("another account came to the front".to_owned());
                }
                known.with_borrow_mut(|known| known.store(account, list));
                Ok(())
            }

            pub async fn settle(known: &'static Known) -> Result<(), String> {
                const SETTLED_MS: u32 = 45_000;
                thread_local! {
                    static CHANGES: Cell<u64> = const { Cell::new(0) };
                }
                let change = CHANGES.get() + 1;
                CHANGES.set(change);
                sleep(SETTLED_MS).await;
                let Some(account) = current_user() else {
                    return Err("no account is in front".to_owned());
                };
                let list = stored().await?;
                if CHANGES.get() == change && current_user() == Some(account) {
                    known.with_borrow_mut(|known| known.signed_in(account, list));
                }
                Ok(())
            }

            pub fn follow(tag: u32) -> Result<Vec<Subscription>, GatewayError> {
                let all = Filter {
                    channel: None,
                    guild: None,
                    author: None,
                };
                let mut held = [CHANGED[0], CHANGED[1], REMOVED]
                    .into_iter()
                    .map(|event| subscribe(tag, &$crate::in_front(event), all))
                    .collect::<Result<Vec<_>, _>>()?;
                held.extend(subscribe(tag, READY, all));
                Ok(held)
            }

            pub fn take(known: &'static Known, payload: &Payload) {
                let json = payload.json();
                let event = payload.event();
                if event == READY {
                    let account = json.get("user").and_then(|user| user.get("id")?.unsigned());
                    if let Some(account) = account.filter(|_| account == current_user())
                        && let Some(list) = json.get("relationships").map(|list| list.items())
                        && !list.is_empty()
                    {
                        let list = list.iter().filter_map(|one| from_json(one, None));
                        known.with_borrow_mut(|known| known.signed_in(account, list));
                    }
                    return;
                }
                let Some(user) = user_of(&json) else {
                    return;
                };
                known.with_borrow_mut(|known| {
                    if event == REMOVED {
                        known.remove(user);
                    } else if CHANGED.contains(&event.as_str()) {
                        if let Some(relationship) = from_json(&json, known.get(user)) {
                            known.change(relationship);
                        }
                    }
                });
            }

            fn user_of(json: &Value) -> Option<u64> {
                ["id", "user_id"]
                    .iter()
                    .find_map(|key| json.get(key)?.unsigned())
                    .or_else(|| json.get("user")?.get("id")?.unsigned())
            }

            fn from_json(json: &Value, before: Option<&Relationship>) -> Option<Relationship> {
                let user = json.get("user");
                let text = |key| user.as_ref()?.get(key)?.text();
                Some(Relationship {
                    user: user_of(json)?,
                    kind: json
                        .get("type")
                        .and_then(|kind| kind.unsigned())
                        .unwrap_or_else(|| before.map_or(0, |one| one.kind)),
                    ignored: json
                        .get("user_ignored")
                        .and_then(|flag| flag.boolean())
                        .unwrap_or_else(|| before.is_some_and(|one| one.ignored)),
                    username: text("username"),
                    discriminator: text("discriminator"),
                })
            }

            fn from_row(row: &[Field]) -> Option<Relationship> {
                let text = |at: usize| match row.get(at) {
                    Some(Field::Text(text)) => Some(text.clone()),
                    _ => None,
                };
                let number = |at: usize| match row.get(at) {
                    Some(Field::Integer(number)) => u64::try_from(*number).ok(),
                    _ => None,
                };
                Some(Relationship {
                    user: text(0)?.parse().ok()?,
                    kind: number(1)?,
                    ignored: number(2) == Some(1),
                    username: text(3),
                    discriminator: text(4),
                })
            }
        }
    };
}

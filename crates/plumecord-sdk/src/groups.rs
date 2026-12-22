pub const GROUP_CHATS: &str = "SELECT \
    json_extract(CAST(c.v AS TEXT), '$.id'), \
    json_extract(CAST(c.v AS TEXT), '$.name'), \
    json_extract(CAST(c.v AS TEXT), '$.icon'), \
    (SELECT COUNT(*) FROM json_each(CAST(c.v AS TEXT), '$.recipient_ids')), \
    (SELECT group_concat(COALESCE( \
        json_extract(CAST(r.v AS TEXT), '$.nickname'), \
        json_extract(CAST(u.v AS TEXT), '$.global_name'), \
        json_extract(CAST(u.v AS TEXT), '$.username')), ', ') \
        FROM json_each(CAST(c.v AS TEXT), '$.recipient_ids') one \
        LEFT JOIN users u ON u.k = printf('%020d', one.value) \
        LEFT JOIN relationships r ON r.k = u.k) \
    FROM channels c WHERE c.k GLOB '00000000000000000000:*' \
    AND json_extract(CAST(c.v AS TEXT), '$.type') = 3 \
    AND (?1 = '' OR EXISTS (SELECT 1 \
        FROM json_each(CAST(c.v AS TEXT), '$.recipient_ids') one WHERE one.value = ?1)) \
    ORDER BY CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER) DESC";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupChat {
    pub id: u64,
    pub name: String,
    pub icon: Option<String>,
    pub members: u64,
}

impl GroupChat {
    #[must_use]
    pub fn new(
        id: u64,
        name: Option<String>,
        icon: Option<String>,
        others: u64,
        people: Option<String>,
    ) -> Self {
        let name = [name, people]
            .into_iter()
            .flatten()
            .find(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Unnamed group".to_owned());
        Self {
            id,
            name,
            icon,
            members: others + 1,
        }
    }

    #[must_use]
    pub fn picture(&self) -> Option<String> {
        let icon = self.icon.as_deref()?;
        Some(format!(
            "https://cdn.discordapp.com/channel-icons/{}/{icon}.png?size=80",
            self.id
        ))
    }
}

#[macro_export]
macro_rules! group_chats {
    ($($host:tt)+) => {
        mod group_chats {
            use $crate::{GROUP_CHATS, GroupChat};

            use $($host)+::stores::{Cell, sql};

            pub async fn with(user: Option<u64>) -> Result<Vec<GroupChat>, String> {
                let user = user.map_or_else(String::new, |user| user.to_string());
                let found = sql(GROUP_CHATS.to_owned(), vec![user]).await?;
                Ok(found.rows.iter().filter_map(|row| from_row(row)).collect())
            }

            fn from_row(row: &[Cell]) -> Option<GroupChat> {
                let text = |at: usize| match row.get(at) {
                    Some(Cell::Text(text)) => Some(text.clone()),
                    _ => None,
                };
                let others = match row.get(3) {
                    Some(Cell::Integer(others)) => u64::try_from(*others).ok()?,
                    _ => return None,
                };
                Some(GroupChat::new(
                    text(0)?.parse().ok()?,
                    text(1),
                    text(2),
                    others,
                    text(4),
                ))
            }
        }
    };
}

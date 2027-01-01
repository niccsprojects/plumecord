use crate::fields;
use crate::sunbird::plugin::settings::Spec;
use crate::sunbird::plugin::tweaks::{Held as Switch, take};

const SORT: &str = "forumSort";
const LAYOUT: &str = "forumLayout";
const THEIRS: &str = "forum";
const NOT_FOUND: &str = "The forums were not found in this Discord version";

pub fn settings() -> [Spec; 2] {
    [
        fields::select(
            SORT,
            "Sort by",
            "",
            &[
                ("active", "Recently Active"),
                ("posted", "Date Posted"),
                (THEIRS, "As the forum wants"),
            ],
        ),
        fields::select(
            LAYOUT,
            "Layout",
            "",
            &[
                ("list", "List"),
                ("gallery", "Gallery"),
                (THEIRS, "As the forum wants"),
            ],
        ),
    ]
}

pub fn found() -> Result<(), String> {
    take("forum-layout-list")
        .map(drop)
        .map_err(|_| NOT_FOUND.to_owned())
}

pub fn chosen() -> Vec<Switch> {
    [("forum-sort-", SORT), ("forum-layout-", LAYOUT)]
        .into_iter()
        .filter_map(|(switch, key)| {
            let picked = fields::text_of(key);
            (picked != THEIRS).then(|| take(&format!("{switch}{picked}")).ok())?
        })
        .collect()
}

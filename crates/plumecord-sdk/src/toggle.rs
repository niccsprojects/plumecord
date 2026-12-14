pub trait ToggleSet: Copy + Eq + 'static {
    const ALL: &'static [Self];

    fn id(self) -> &'static str;

    fn default_on(self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable(pub String);

impl From<&str> for Unavailable {
    fn from(reason: &str) -> Self {
        Self(reason.to_owned())
    }
}

impl From<String> for Unavailable {
    fn from(reason: String) -> Self {
        Self(reason)
    }
}

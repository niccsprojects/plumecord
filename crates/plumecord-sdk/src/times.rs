#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeStyle {
    Clock,
    ClockWithSeconds,
    Date,
    DateAndClock,
    Written(u8),
}

impl TimeStyle {
    #[must_use]
    pub fn key(self, seconds: i64) -> String {
        let style = char::from(match self {
            Self::Clock => b't',
            Self::ClockWithSeconds => b'T',
            Self::Date => b'm',
            Self::DateAndClock => b'M',
            Self::Written(letter) => letter,
        });
        format!("sunbird:time:{style}:{seconds}")
    }
}

#[macro_export]
macro_rules! times {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod times {
            pub use $crate::TimeStyle;

            use $($host)+::json::Value;
            use $($host)+::storage;

            pub fn shown(seconds: i64, style: TimeStyle) -> String {
                storage::get(&style.key(seconds))
                    .and_then(|json| Value::parse(&json)?.text())
                    .unwrap_or_default()
            }

            pub fn shown_ms(ms: u64, style: TimeStyle) -> String {
                shown(i64::try_from(ms / 1000).unwrap_or_default(), style)
            }
        }
    };
}

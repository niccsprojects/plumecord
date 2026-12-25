#[macro_export]
macro_rules! fields {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod fields {
            use $($host)+::settings::{Choice, Kind, Select, Spec, SwitchSpec, Value, get};

            fn spec(key: &str, title: &str, description: &str, kind: Kind) -> Spec {
                Spec {
                    key: key.to_owned(),
                    title: title.to_owned(),
                    description: (!description.is_empty()).then(|| description.to_owned()),
                    kind,
                }
            }

            pub fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
                let kind = Kind::Switch(SwitchSpec {
                    default,
                    holds: None,
                });
                spec(key, title, description, kind)
            }

            pub fn text(key: &str, title: &str, description: &str, default: &str) -> Spec {
                spec(key, title, description, Kind::Text(default.to_owned()))
            }

            pub fn number(key: &str, title: &str, description: &str, default: f64) -> Spec {
                spec(key, title, description, Kind::Number(default))
            }

            pub fn button(key: &str, title: &str, description: &str) -> Spec {
                spec(key, title, description, Kind::Button(None))
            }

            pub fn select(
                key: &str,
                title: &str,
                description: &str,
                options: &[(&str, &str)],
            ) -> Spec {
                let first = options.first().map_or("", |&(value, _)| value);
                select_from(key, title, description, options, first)
            }

            pub fn select_from(
                key: &str,
                title: &str,
                description: &str,
                options: &[(&str, &str)],
                default: &str,
            ) -> Spec {
                let options = options
                    .iter()
                    .map(|&(value, label)| Choice {
                        value: value.to_owned(),
                        label: label.to_owned(),
                    })
                    .collect();
                let default = default.to_owned();
                spec(key, title, description, Kind::Select(Select { default, options }))
            }

            pub fn is_on(key: &str) -> bool {
                matches!(get(key), Value::Switch(true))
            }

            pub fn text_of(key: &str) -> String {
                match get(key) {
                    Value::Text(text) => text,
                    _ => String::new(),
                }
            }

            pub fn number_of(key: &str) -> Option<f64> {
                match get(key) {
                    Value::Number(number) if number.is_finite() => Some(number),
                    _ => None,
                }
            }
        }
    };
}

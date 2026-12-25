#[macro_export]
macro_rules! json {
    ($($host:tt)+) => {
        #[allow(dead_code)]
        mod json {
            use $($host)+::json::Value;

            pub fn text(json: &Value, key: &str) -> Option<String> {
                json.get(key)?.text().filter(|text| !text.is_empty())
            }

            pub fn unsigned(json: &Value, key: &str) -> Option<u64> {
                json.get(key)?.unsigned()
            }

            pub fn flag(json: &Value, key: &str) -> bool {
                json.get(key).and_then(|flag| flag.boolean()) == Some(true)
            }

            pub fn items(json: &Value, key: &str) -> Vec<Value> {
                json.get(key).map_or_default(|list| list.items())
            }
        }
    };
}

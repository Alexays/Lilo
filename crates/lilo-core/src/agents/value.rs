//! JSON values that threads hand to each other.
use stitch_sdk::json::{self, Value};

pub type Json = Value<'static>;

/// `object! { "key" => value, ... }`; a null value stays in the object.
#[macro_export]
macro_rules! object {
    ($($key:expr => $value:expr),* $(,)?) => {
        $crate::agents::value::Json::Object(vec![
            $(($key.into(), $crate::agents::value::ToJson::json($value))),*
        ])
    };
}

pub trait ToJson {
    fn json(self) -> Json;
}

impl ToJson for Json {
    fn json(self) -> Json {
        self
    }
}

impl ToJson for &str {
    fn json(self) -> Json {
        Json::String(self.to_owned().into())
    }
}

impl ToJson for String {
    fn json(self) -> Json {
        Json::String(self.into())
    }
}

impl ToJson for &String {
    fn json(self) -> Json {
        self.as_str().json()
    }
}

impl ToJson for bool {
    fn json(self) -> Json {
        Json::Bool(self)
    }
}

impl ToJson for f64 {
    fn json(self) -> Json {
        Json::Number(self)
    }
}

impl ToJson for i64 {
    fn json(self) -> Json {
        i32::try_from(self).map_or_else(|_| Json::Number(self as f64), Json::Int)
    }
}

impl ToJson for usize {
    fn json(self) -> Json {
        i32::try_from(self).map_or_else(|_| Json::Number(self as f64), Json::Int)
    }
}

impl ToJson for i32 {
    fn json(self) -> Json {
        Json::Int(self)
    }
}

impl<T: ToJson> ToJson for Option<T> {
    fn json(self) -> Json {
        self.map_or(Json::Null, ToJson::json)
    }
}

impl<T: ToJson> ToJson for Vec<T> {
    fn json(self) -> Json {
        Json::Array(self.into_iter().map(ToJson::json).collect())
    }
}

pub fn write(out: &mut Vec<u8>, value: &Value<'_>) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Int(number) => json::number(out, f64::from(*number)),
        Value::Number(number) => json::number(out, *number),
        Value::String(text) => json::string(out, text),
        Value::Array(items) => {
            out.push(b'[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                write(out, item);
            }
            out.push(b']');
        }
        Value::Object(fields) => {
            out.push(b'{');
            for (at, (key, item)) in fields.iter().enumerate() {
                if at > 0 {
                    out.push(b',');
                }
                json::string(out, key);
                out.push(b':');
                write(out, item);
            }
            out.push(b'}');
        }
    }
}

pub fn text(value: &Value<'_>) -> String {
    let mut out = Vec::new();
    write(&mut out, value);
    String::from_utf8_lossy(&out).into_owned()
}

pub fn read(text: &[u8]) -> Option<Json> {
    json::parse(text).ok().map(Value::into_owned)
}

/// The string under `key`.
pub fn string<'v>(value: &'v Value<'_>, key: &str) -> Option<&'v str> {
    value.get(key).and_then(Value::as_str)
}

/// Replaces or adds `key`.
pub fn set(value: &mut Json, key: &'static str, item: impl ToJson) {
    if let Json::Object(fields) = value {
        let item = item.json();
        if let Some((_, known)) = fields.iter_mut().find(|(name, _)| name == key) {
            *known = item;
        } else {
            fields.push((key.into(), item));
        }
    }
}

#[test]
fn a_value_writes_whole_numbers_without_a_point() {
    let value = object! { "id" => 5_000_000_000_i64, "half" => 0.5, "none" => None::<bool>, "list" => vec!["a\n"] };
    let wrote = text(&value);
    assert_eq!(
        wrote,
        r#"{"id":5000000000,"half":0.5,"none":null,"list":["a\n"]}"#
    );
    assert_eq!(read(wrote.as_bytes()), Some(value));
}

//! JSON parsing that rejects duplicate keys and unsafe numeric values.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value};

use crate::schema::{MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH};

const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

struct StrictValue(Value);

impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = StrictValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("strict JSON")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        if !(-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&value) {
            return Err(E::custom("integer outside IEEE-754 safe range"));
        }
        Ok(StrictValue(Value::Number(value.into())))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        if value > MAX_SAFE_INTEGER as u64 {
            return Err(E::custom("integer outside IEEE-754 safe range"));
        }
        Ok(StrictValue(Value::Number(value.into())))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        if !value.is_finite() {
            return Err(E::custom("non-finite number"));
        }
        if value.fract() == 0.0 && value.abs() > MAX_SAFE_INTEGER as f64 {
            return Err(E::custom("integer outside IEEE-754 safe range"));
        }
        match Number::from_f64(value) {
            Some(number) => Ok(StrictValue(Value::Number(number))),
            None => Err(E::custom("non-finite number")),
        }
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(StrictValue(Value::String(value.to_owned())))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::String(value)))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Null))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Null))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<StrictValue>()? {
            values.push(value.0);
        }
        Ok(StrictValue(Value::Array(values)))
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = BTreeMap::new();
        while let Some((key, value)) = map.next_entry::<String, StrictValue>()? {
            if values.insert(key, value.0).is_some() {
                return Err(serde::de::Error::custom("duplicate JSON key"));
            }
        }
        Ok(StrictValue(Value::Object(values.into_iter().collect())))
    }
}

/// Parse JSON bytes without accepting duplicate keys or unsafe numeric values.
pub fn parse_strict_json(input: &[u8]) -> Result<Value, serde_json::Error> {
    serde_json::from_slice::<StrictValue>(input).map(|value| value.0)
}

/// Parse bounded untrusted JSON before schema validation or compilation.
#[derive(Debug, thiserror::Error)]
#[error("invalid JSON")]
pub struct StrictJsonError;

pub fn parse_bounded_json(
    input: &[u8],
    max_bytes: usize,
    max_depth: usize,
) -> Result<Value, StrictJsonError> {
    if input.len() > max_bytes {
        return Err(StrictJsonError);
    }
    let value = parse_strict_json(input).map_err(|_| StrictJsonError)?;
    let mut pending = vec![(&value, 1usize)];
    while let Some((node, depth)) = pending.pop() {
        if depth > max_depth {
            return Err(StrictJsonError);
        }
        match node {
            Value::Array(items) => pending.extend(items.iter().map(|item| (item, depth + 1))),
            Value::Object(items) => pending.extend(items.values().map(|item| (item, depth + 1))),
            _ => {}
        }
    }
    Ok(value)
}

/// Validate raw framework arguments using the same admission limits as invocation.
/// The parsed value is intentionally not returned: Runtime validates the eventual
/// executable argument object against the current registered contract again.
pub fn validate_framework_json(input: &[u8]) -> Result<(), StrictJsonError> {
    parse_bounded_json(input, MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::{parse_bounded_json, parse_strict_json, validate_framework_json};
    use crate::schema::{MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH};
    use proptest::prelude::*;

    #[test]
    fn rejects_duplicate_keys_at_any_depth() {
        assert!(parse_strict_json(br#"{"a":1,"a":2}"#).is_err());
        assert!(parse_strict_json(br#"{"x":{"a":1,"a":2}}"#).is_err());
    }

    #[test]
    fn rejects_unsafe_or_nonfinite_numbers() {
        for input in [
            "9007199254740992",
            "-9007199254740992",
            "1e100",
            "NaN",
            "Infinity",
        ] {
            assert!(parse_strict_json(input.as_bytes()).is_err());
        }
        assert!(parse_strict_json(br#""9007199254740992""#).is_ok());
    }

    #[test]
    fn bounded_parser_rejects_bytes_and_depth() {
        assert!(parse_bounded_json(br#"{"x":1}"#, 6, 64).is_err());
        assert!(parse_bounded_json(br#"{"x":1}"#, 7, 2).is_ok());
        assert!(parse_bounded_json(br#"{"x":1}"#, 7, 1).is_err());
    }

    #[test]
    fn framework_entry_reuses_strict_bounded_admission() {
        for input in [
            br#"{"x":1,"x":2}"#.as_slice(),
            br#"{"x":NaN}"#.as_slice(),
            br#"{"x":Infinity}"#.as_slice(),
            br#"{"x":9007199254740992}"#.as_slice(),
        ] {
            assert!(validate_framework_json(input).is_err());
        }
        assert!(validate_framework_json(br#"{"x":"9007199254740992"}"#).is_ok());
        assert!(validate_framework_json(&vec![b' '; MAX_ARGUMENT_BYTES + 1]).is_err());
        let too_deep = format!(
            "{}0{}",
            "[".repeat(MAX_JSON_DEPTH),
            "]".repeat(MAX_JSON_DEPTH)
        );
        assert!(validate_framework_json(too_deep.as_bytes()).is_err());
    }

    proptest! {
        #[test]
        fn safe_integers_round_trip(value in -9_007_199_254_740_991i64..=9_007_199_254_740_991i64) {
            let parsed = parse_strict_json(value.to_string().as_bytes()).unwrap();
            prop_assert_eq!(parsed.as_i64(), Some(value));
        }

        #[test]
        fn repeated_arbitrary_key_is_rejected(key in "[a-z]{1,12}") {
            let input = format!("{{\"{key}\":1,\"{key}\":2}}");
            prop_assert!(parse_strict_json(input.as_bytes()).is_err());
        }

        #[test]
        fn raw_framework_entry_agrees_with_bounded_parser(data in proptest::collection::vec(any::<u8>(), 0..256)) {
            prop_assert_eq!(
                validate_framework_json(&data).is_ok(),
                parse_bounded_json(&data, MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH).is_ok(),
            );
        }
    }
}

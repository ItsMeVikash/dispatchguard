//! Strict-input RFC 8785 canonicalization.

use thiserror::Error;

use crate::strict_json::parse_strict_json;

/// Errors are deliberately redacted because JSON input may contain secrets.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CanonicalizationError {
    #[error("invalid JSON input")]
    InvalidInput,
    #[error("JSON canonicalization failed")]
    Serialization,
}

/// Return RFC 8785 canonical UTF-8 bytes for strictly admitted JSON input.
pub fn canonicalize_strict_json(input: &[u8]) -> Result<Vec<u8>, CanonicalizationError> {
    let value = parse_strict_json(input).map_err(|_| CanonicalizationError::InvalidInput)?;
    serde_json_canonicalizer::to_vec(&value).map_err(|_| CanonicalizationError::Serialization)
}

#[cfg(test)]
mod tests {
    use super::canonicalize_strict_json;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn canonicalization_is_idempotent(value in any::<i64>()) {
            let value = value.clamp(-9_007_199_254_740_991, 9_007_199_254_740_991);
            let input = format!("{{\"z\":{value},\"a\":[true,null]}}");
            let first = canonicalize_strict_json(input.as_bytes()).unwrap();
            let second = canonicalize_strict_json(&first).unwrap();
            prop_assert_eq!(first, second);
        }

        #[test]
        fn property_order_is_irrelevant(a in any::<i32>(), b in any::<i32>()) {
            let left = format!("{{\"z\":{b},\"a\":{a}}}");
            let right = format!("{{\"a\":{a},\"z\":{b}}}");
            let canonical_left = canonicalize_strict_json(left.as_bytes()).unwrap();
            let canonical_right = canonicalize_strict_json(right.as_bytes()).unwrap();
            prop_assert_eq!(canonical_left, canonical_right);
        }
    }
}

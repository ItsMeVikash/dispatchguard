//! Offline Draft 2020-12 validation for trusted tool schemas.

use jsonschema::{PatternOptions, Validator, draft202012};
use serde_json::Value;
use thiserror::Error;

pub const MAX_SCHEMA_BYTES: usize = 262_144;
pub const MAX_ARGUMENT_BYTES: usize = 1_048_576;
pub const MAX_JSON_DEPTH: usize = 64;

#[derive(Debug, Error)]
#[error("invalid JSON Schema")]
pub struct SchemaError;

pub struct CompiledSchema(Validator);

impl std::fmt::Debug for CompiledSchema {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CompiledSchema")
    }
}

impl CompiledSchema {
    pub fn compile(schema: &Value) -> Result<Self, SchemaError> {
        check_schema(schema)?;
        draft202012::meta::validate(schema).map_err(|_| SchemaError)?;
        let validator = draft202012::options()
            .offline()
            .with_pattern_options(PatternOptions::regex())
            .build(schema)
            .map_err(|_| SchemaError)?;
        Ok(Self(validator))
    }

    pub fn is_valid(&self, arguments: &Value) -> bool {
        self.0.is_valid(arguments)
    }
}

pub fn check_schema(schema: &Value) -> Result<(), SchemaError> {
    let mut pending = vec![schema];
    while let Some(node) = pending.pop() {
        let Value::Object(map) = node else {
            if node.is_boolean() {
                continue;
            }
            return Err(SchemaError);
        };
        if let Some(dialect) = map.get("$schema")
            && dialect.as_str() != Some("https://json-schema.org/draft/2020-12/schema")
        {
            return Err(SchemaError);
        }
        for (key, value) in map {
            if !KNOWN_KEYWORDS.contains(&key.as_str()) {
                return Err(SchemaError);
            }
            if (key == "$ref" || key == "$dynamicRef")
                && !value
                    .as_str()
                    .is_some_and(|reference| reference.starts_with('#'))
            {
                return Err(SchemaError);
            }
            if SINGLE_SCHEMAS.contains(&key.as_str()) {
                pending.push(value);
            }
            if SCHEMA_MAPS.contains(&key.as_str()) {
                let children = value.as_object().ok_or(SchemaError)?;
                pending.extend(children.values());
            }
            if SCHEMA_ARRAYS.contains(&key.as_str()) {
                let children = value.as_array().ok_or(SchemaError)?;
                pending.extend(children);
            }
        }
    }
    Ok(())
}

const SINGLE_SCHEMAS: &[&str] = &[
    "additionalProperties",
    "additionalItems",
    "contains",
    "contentSchema",
    "else",
    "if",
    "items",
    "not",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
];
const SCHEMA_MAPS: &[&str] = &[
    "$defs",
    "definitions",
    "dependentSchemas",
    "patternProperties",
    "properties",
];
const SCHEMA_ARRAYS: &[&str] = &["allOf", "anyOf", "oneOf", "prefixItems"];
const KNOWN_KEYWORDS: &[&str] = &[
    "$schema",
    "$id",
    "$anchor",
    "$dynamicAnchor",
    "$ref",
    "$dynamicRef",
    "$defs",
    "$comment",
    "type",
    "enum",
    "const",
    "default",
    "examples",
    "title",
    "description",
    "readOnly",
    "writeOnly",
    "deprecated",
    "multipleOf",
    "maximum",
    "exclusiveMaximum",
    "minimum",
    "exclusiveMinimum",
    "maxLength",
    "minLength",
    "pattern",
    "format",
    "maxItems",
    "minItems",
    "uniqueItems",
    "maxContains",
    "minContains",
    "contains",
    "items",
    "prefixItems",
    "unevaluatedItems",
    "maxProperties",
    "minProperties",
    "required",
    "dependentRequired",
    "properties",
    "patternProperties",
    "additionalProperties",
    "propertyNames",
    "unevaluatedProperties",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
    "dependentSchemas",
    "contentEncoding",
    "contentMediaType",
    "contentSchema",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn draft_2020_12_validates_local_references_and_boolean_schemas() {
        let schema = json!({"$defs":{"amount":{"type":"integer","minimum":1}},
            "type":"object","properties":{"amount":{"$ref":"#/$defs/amount"}},"required":["amount"]});
        let validator = CompiledSchema::compile(&schema).unwrap();
        assert!(validator.is_valid(&json!({"amount":2})));
        assert!(!validator.is_valid(&json!({"amount":0})));
        assert!(
            CompiledSchema::compile(&json!(true))
                .unwrap()
                .is_valid(&json!({}))
        );
        assert!(
            !CompiledSchema::compile(&json!(false))
                .unwrap()
                .is_valid(&json!({}))
        );
    }

    #[test]
    fn profile_rejects_external_unknown_and_backtracking() {
        for schema in [
            json!({"$ref":"https://example.com/schema"}),
            json!({"$schema":"http://json-schema.org/draft-07/schema#"}),
            json!({"typ":"object"}),
            json!({"pattern":"(a)\\1"}),
            json!({"type":"not-a-type"}),
        ] {
            assert!(CompiledSchema::compile(&schema).is_err());
        }
    }

    #[test]
    fn format_is_annotation() {
        let validator =
            CompiledSchema::compile(&json!({"type":"string","format":"email"})).unwrap();
        assert!(validator.is_valid(&json!("not an email")));
    }

    #[test]
    fn shared_schema_vectors() {
        let vectors: Value = serde_json::from_str(include_str!(
            "../../../tests/conformance/vectors/schema_validation.json"
        ))
        .unwrap();
        for case in vectors["cases"].as_array().unwrap() {
            let validator = CompiledSchema::compile(&case["schema"]).unwrap();
            assert_eq!(
                validator.is_valid(&case["arguments"]),
                case["valid"].as_bool().unwrap(),
                "{}",
                case["name"]
            );
        }
        for schema in vectors["invalid_schemas"].as_array().unwrap() {
            assert!(CompiledSchema::compile(schema).is_err());
        }
    }
}

//! Offline Draft 2020-12 validation for trusted tool schemas.

use std::collections::HashSet;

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

    /// MCP-only profile for the statically reachable x-mcp-header extension.
    /// The allowlist pairs JSON Pointer paths with full Mcp-Param-* names.
    pub fn compile_mcp(
        schema: &Value,
        allowed_headers: &HashSet<(String, String)>,
    ) -> Result<Self, SchemaError> {
        check_schema_profile(schema, true)?;
        let mut seen = HashSet::new();
        check_mcp_headers(schema, Some(Vec::new()), allowed_headers, &mut seen)?;
        draft202012::meta::validate(schema).map_err(|_| SchemaError)?;
        let validator = draft202012::options()
            .offline()
            .with_pattern_options(PatternOptions::regex())
            .build(schema)
            .map_err(|_| SchemaError)?;
        Ok(Self(validator))
    }
}

pub fn check_schema(schema: &Value) -> Result<(), SchemaError> {
    check_schema_profile(schema, false)
}

fn check_schema_profile(schema: &Value, allow_mcp_header: bool) -> Result<(), SchemaError> {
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
            if !KNOWN_KEYWORDS.contains(&key.as_str())
                && !(allow_mcp_header && key == "x-mcp-header")
            {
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

fn check_mcp_headers(
    node: &Value,
    reachable_path: Option<Vec<String>>,
    allowed: &HashSet<(String, String)>,
    seen: &mut HashSet<String>,
) -> Result<(), SchemaError> {
    let Some(map) = node.as_object() else {
        return Ok(());
    };
    if let Some(header) = map.get("x-mcp-header") {
        let path = reachable_path
            .as_ref()
            .filter(|path| !path.is_empty())
            .ok_or(SchemaError)?;
        let suffix = header.as_str().ok_or(SchemaError)?;
        if suffix.is_empty() || !suffix.bytes().all(is_http_token_char) {
            return Err(SchemaError);
        }
        if !matches!(
            map.get("type").and_then(Value::as_str),
            Some("integer" | "string" | "boolean")
        ) {
            return Err(SchemaError);
        }
        let full_name = format!("Mcp-Param-{suffix}");
        let pointer = format!("/{}", path.join("/"));
        if !allowed.contains(&(pointer, full_name.clone()))
            || !seen.insert(full_name.to_ascii_lowercase())
        {
            return Err(SchemaError);
        }
    }
    for (key, value) in map {
        if key == "properties" {
            let properties = value.as_object().ok_or(SchemaError)?;
            for (name, child) in properties {
                let path = reachable_path.as_ref().map(|parent| {
                    let mut path = parent.clone();
                    path.push(name.replace('~', "~0").replace('/', "~1"));
                    path
                });
                check_mcp_headers(child, path, allowed, seen)?;
            }
        } else if key != "x-mcp-header" {
            check_mcp_headers(value, None, allowed, seen)?;
        }
    }
    Ok(())
}

fn is_http_token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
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
    use proptest::prelude::*;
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

    #[test]
    fn mcp_header_profile_requires_exact_trusted_path_and_name() {
        let schema = json!({
            "type":"object",
            "properties": {
                "location": {"type":"object","properties": {
                    "region": {"type":"string","x-mcp-header":"Region"}
                }}
            }
        });
        let allowed =
            HashSet::from([("/location/region".to_owned(), "Mcp-Param-Region".to_owned())]);
        assert!(CompiledSchema::compile(&schema).is_err());
        assert!(CompiledSchema::compile_mcp(&schema, &allowed).is_ok());
        assert!(CompiledSchema::compile_mcp(&schema, &HashSet::new()).is_err());
    }

    #[test]
    fn mcp_header_profile_rejects_invalid_or_unreachable_annotations() {
        let allowed = HashSet::from([
            ("/region".to_owned(), "Mcp-Param-Region".to_owned()),
            ("/other".to_owned(), "Mcp-Param-region".to_owned()),
        ]);
        for schema in [
            json!({"type":"object","properties":{"region":{"type":"number","x-mcp-header":"Region"}}}),
            json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Bad Header"}}}),
            json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region\r\n"}}}),
            json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":""}}}),
            json!({"type":"object","properties":{"region":{"$ref":"#/$defs/r"}},"$defs":{"r":{"type":"string","x-mcp-header":"Region"}}}),
            json!({"type":"object","items":{"type":"string","x-mcp-header":"Region"}}),
            json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"},"other":{"type":"string","x-mcp-header":"region"}}}),
            json!({"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region","unexpected":true}}}),
        ] {
            assert!(
                CompiledSchema::compile_mcp(&schema, &allowed).is_err(),
                "{schema}"
            );
        }
    }

    proptest! {
        #[test]
        fn mcp_header_suffix_never_admits_non_token_bytes(suffix in ".{0,40}") {
            let schema = json!({"type":"object","properties":{
                "region":{"type":"string","x-mcp-header":suffix}
            }});
            let allow = HashSet::from([(
                "/region".to_owned(), format!("Mcp-Param-{suffix}"),
            )]);
            let valid = !suffix.is_empty() && suffix.bytes().all(is_http_token_char);
            prop_assert_eq!(CompiledSchema::compile_mcp(&schema, &allow).is_ok(), valid);
        }
    }
}

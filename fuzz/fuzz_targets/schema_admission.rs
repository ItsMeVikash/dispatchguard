#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let fixed = serde_json::json!({"type":"object","properties":{"value":{"type":"string","pattern":"^[a-z]+$"}}});
    if let Ok(validator) = dispatchguard_core::schema::CompiledSchema::compile(&fixed) {
        if let Ok(arguments) = dispatchguard_core::strict_json::parse_bounded_json(
            data,
            dispatchguard_core::schema::MAX_ARGUMENT_BYTES,
            dispatchguard_core::schema::MAX_JSON_DEPTH,
        ) {
            let _ = validator.is_valid(&arguments);
        }
    }
    if let Ok(schema) = dispatchguard_core::strict_json::parse_bounded_json(
        data,
        dispatchguard_core::schema::MAX_SCHEMA_BYTES,
        dispatchguard_core::schema::MAX_JSON_DEPTH,
    ) {
        if let Ok(validator) = dispatchguard_core::schema::CompiledSchema::compile(&schema) {
            let _ = validator.is_valid(&serde_json::json!({"value":"abc"}));
        }
    }
});

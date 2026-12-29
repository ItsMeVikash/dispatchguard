#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = dispatchguard_core::strict_json::parse_strict_json(data);
    let framework = dispatchguard_core::strict_json::validate_framework_json(data);
    let bounded = dispatchguard_core::strict_json::parse_bounded_json(
        data,
        dispatchguard_core::schema::MAX_ARGUMENT_BYTES,
        dispatchguard_core::schema::MAX_JSON_DEPTH,
    );
    assert_eq!(framework.is_ok(), bounded.is_ok());
});

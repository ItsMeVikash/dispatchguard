#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = dispatchguard_core::strict_json::parse_strict_json(data);
});

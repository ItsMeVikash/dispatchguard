#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(first) = dispatchguard_core::canonical::canonicalize_strict_json(data) {
        let second = dispatchguard_core::canonical::canonicalize_strict_json(&first);
        assert_eq!(second.as_deref(), Ok(first.as_slice()));
    }
});

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(contract) = dispatchguard_core::contract::ToolContract::from_json(data) {
        let first = dispatchguard_core::fingerprint::compute_contract_hashes(&contract);
        let second = dispatchguard_core::fingerprint::compute_contract_hashes(&contract);
        assert_eq!(first, second);
        if let Ok(hashes) = first {
            assert_eq!(hashes.server_structural_hash.to_hex().len(), 64);
            assert_eq!(hashes.server_semantic_hash.to_hex().len(), 64);
            assert_eq!(hashes.local_contract_hash.to_hex().len(), 64);
        }
    }
});

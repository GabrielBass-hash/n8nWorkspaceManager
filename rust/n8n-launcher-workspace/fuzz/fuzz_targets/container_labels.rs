#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Les trois formes de labels (objet, chaîne JSON, chaîne plate) doivent
    // être parsées sans panique, y compris sur des entrées tronquées.
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = n8n_launcher::docker::manager::parse_container_labels(&value);
    }
});

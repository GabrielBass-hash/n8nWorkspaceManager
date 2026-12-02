#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Le masquage doit accepter n'importe quelle chaîne UTF-8 sans paniquer.
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = n8n_launcher::monitoring::redaction::redact(text);
    }
});

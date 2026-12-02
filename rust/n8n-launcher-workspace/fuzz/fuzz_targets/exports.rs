#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // `create_payload` ne doit jamais paniquer sur un export arbitraire : il
    // filtre les clés inconnues et les valeurs mal typées.
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = n8n_launcher::n8n::exports::create_payload(&value);
    }
});

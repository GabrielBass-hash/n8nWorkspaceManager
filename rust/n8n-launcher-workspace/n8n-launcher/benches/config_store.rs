//! Benchmark FEAT-12 : ouverture de `launcher.db` avec 100 workspaces.
//!
//! `ConfigStore::connect` est le coût dominant d'un `load`/`save` : on le
//! mesure isolément pour ne pas confondre SQLite avec la sérialisation JSON des
//! workspaces.

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

use n8n_launcher::core::config::ConfigStore;
use n8n_launcher::core::models::{AppConfig, DbConfig, DbMode, Workspace};

/// Construit une configuration de 100 workspaces dans *dir*.
fn config_with_100_workspaces(dir: &std::path::Path) -> AppConfig {
    let mut config = AppConfig::new(
        "owner@example.com".to_string(),
        "Password123".to_string(),
        dir.join("work"),
    );
    for i in 0..100u16 {
        config.workspaces.push(Workspace::new(
            format!("ws-{i}"),
            format!("Workspace {i}"),
            dir.join(format!("ws-{i}")),
            5678 + i,
            DbConfig::new(DbMode::NONE),
        ));
    }
    config
}

fn bench_connect(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::new(dir.path().join("launcher.db"));
    store
        .save(&config_with_100_workspaces(dir.path()))
        .expect("écriture de la configuration de benchmark");

    c.bench_function("config_store_connect_100_workspaces", |b| {
        b.iter(|| {
            let conn = store.connect().expect("ouverture de la base");
            black_box(conn);
        })
    });
}

criterion_group!(benches, bench_connect);
criterion_main!(benches);

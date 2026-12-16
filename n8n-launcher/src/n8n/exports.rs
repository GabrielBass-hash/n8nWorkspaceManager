//! Export/import planning for workflow JSON.
//! Port de `src/n8n_launcher/n8n/exports.rs`.

use lazy_static::lazy_static;
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Le seul nom de dossier vers lequel le launcher écrit. Consommé par les
/// scripts générés via le jeton ``__CANONICAL_DIRNAME__``.
pub const CANONICAL_DIRNAME: &str = "n8nPipelines";

lazy_static! {
    pub static ref EXPORT_NAME_RE: Regex =
        Regex::new(r"^.+?-(\d+)\.json$").expect("EXPORT_NAME_RE is a valid regex");
}

/// Fichiers JSON racine qui ne sont manifestement pas des exports de workflow.
pub const ROOT_BLOCKLIST: &[&str] = &[
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "composer.json",
    "Pipfile",
    "Pipfile.lock",
    "deno.json",
    "deno.lock",
];

/// Pourquoi un export n'a pas été poussé vers n8n.
pub const SKIP_KNOWN_ID: &str = "id déjà présent dans n8n (lu dans le nom du fichier)";
pub const SKIP_UNREADABLE: &str = "JSON illisible";
pub const SKIP_NOT_A_WORKFLOW: &str = "pas un export de workflow (pas de « nodes »)";
pub const SKIP_KNOWN_NAME: &str = "un workflow de ce nom existe déjà dans n8n";

/// Liste blanche des champs acceptés par le schéma public de création.
/// Le schéma POST valide avec ``additionalProperties: false`` et rejette tout
/// champ réservé au serveur. Les fichiers d'export en contiennent plusieurs
/// (``description``, ``active``, ``triggerCount``, ``shared``, ...).
pub const WORKFLOW_KEYS: &[&str] = &[
    "name",
    "nodes",
    "connections",
    "settings",
    "staticData",
    "pinData",
    "nodeGroups",
    "projectId",
    "parentFolderId",
];

/// Réduit un nom de workflow au jeu de caractères autorisé dans un nom de
/// fichier d'export.
fn _safe_name(value: &str) -> String {
    let text = value.trim();
    if text.is_empty() {
        return "workflow".to_string();
    }
    let safe: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() {
        "workflow".to_string()
    } else {
        safe
    }
}

/// Retourne le nom de fichier d'export du launcher pour un workflow.
pub fn export_filename(name: &str, workflow_id: &str) -> String {
    format!("{}-{}.json", _safe_name(name), workflow_id)
}

/// Retourne le chemin canonique vers lequel l'export d'un workflow est écrit.
pub fn export_path(root: &Path, name: &str, workflow_id: &str) -> PathBuf {
    root.join(CANONICAL_DIRNAME)
        .join(export_filename(name, workflow_id))
}

/// Retourne l'id n8n porté par un nom de fichier d'export du launcher, sinon
/// ``None``. Un fichier nommé ``Meteo-42.json`` porte l'id ``42`` même si le
/// nom du workflow à l'intérieur a changé : cela permet à la réimportation
/// d'ignorer un doublon au lieu de le recréer sous un second nom.
pub fn parse_export_id(filename: &str) -> Option<String> {
    Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|name| EXPORT_NAME_RE.captures(name))
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()))
}

/// Lit le corps d'un fichier d'export, ou ``None`` s'il n'est pas un objet
/// JSON utilisable.
fn _read_body(path: &Path) -> Option<Value> {
    let data = std::fs::read_to_string(path).ok()?;
    let data: Value = parse_json_limited(&data, JSON_RECURSION_LIMIT).ok()?;
    if data.is_object() { Some(data) } else { None }
}

/// Charge un export par son relpath ; ``None`` s'il est inutilisable.
pub fn load_export(root: &Path, relpath: &str) -> Option<Value> {
    let path = root.join(relpath);
    if !path.is_file() {
        return None;
    }
    let body = _read_body(&path)?;
    if body.get("nodes").is_some() {
        Some(body)
    } else {
        None
    }
}

/// Limite de récursion effective de `serde_json` depuis le retrait du feature
/// `unbounded_depth` (128 niveaux). Au-delà, le parsing retourne
/// `Err(RecursionLimitExceeded)` au lieu de faire déborder la pile.
///
/// Un export n8n légitime ne dépasse jamais cette profondeur ; un document
/// pathologique (10 000+ niveaux) est donc rejeté sans panique.
pub(crate) const JSON_RECURSION_LIMIT: usize = 128;

/// Parse une chaîne JSON en provenance d'une source non fiable.
///
/// `serde_json` est compilé sans `unbounded_depth`, donc la limite de
/// récursion par défaut (128) s'applique : un document trop profond est rejeté
/// par `Err(RecursionLimitExceeded)` sans dépassement de pile.
pub(crate) fn parse_json_limited(s: &str, _limit: usize) -> Result<Value, serde_json::Error> {
    serde_json::from_str(s)
}

/// Construit un corps de requête de création accepté par l'API publique.
/// Une liste blanche plutôt qu'une liste noire, car le schéma de création est
/// strict et les fichiers d'export contiennent de nombreux champs en lecture
/// seule. ``settings`` est requis par ce schéma, donc il vaut par défaut un
/// objet vide.
pub fn create_payload(workflow: &Value) -> Value {
    let mut payload = serde_json::Map::new();
    for key in WORKFLOW_KEYS {
        if let Some(v) = workflow.get(key) {
            payload.insert(key.to_string(), v.clone());
        }
    }
    if !payload.contains_key("settings") {
        payload.insert(
            "settings".to_string(),
            Value::Object(serde_json::Map::new()),
        );
    }
    Value::Object(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_export_filename() {
        assert_eq!(
            export_filename("Mon Workflow", "42"),
            "Mon_Workflow-42.json"
        );
        assert_eq!(export_filename("workflow", ""), "workflow-.json");
    }

    #[test]
    fn test_parse_export_id() {
        assert_eq!(parse_export_id("Meteo-42.json"), Some("42".to_string()));
        assert_eq!(parse_export_id("custom.json"), None);
        assert_eq!(
            parse_export_id("n8nPipelines/Meteo-42.json"),
            Some("42".to_string())
        );
    }

    #[test]
    fn test_safe_name() {
        assert_eq!(_safe_name("Mon Workflow!"), "Mon_Workflow_");
        assert_eq!(_safe_name(""), "workflow");
        assert_eq!(_safe_name("   "), "workflow");
        // Le tiret et le souligné sont des caractères sûrs, conservés tels quels.
        assert_eq!(_safe_name("Mon-Workflow"), "Mon-Workflow");
        assert_eq!(_safe_name("Mon_Workflow"), "Mon_Workflow");
    }

    #[test]
    fn test_create_payload() {
        let workflow = serde_json::json!({
            "name": "Test",
            "nodes": [],
            "connections": {},
            "description": "should be dropped",
            "active": true,
        });
        let payload = create_payload(&workflow);
        assert_eq!(payload.get("name").and_then(|v| v.as_str()), Some("Test"));
        assert!(payload.get("nodes").is_some());
        assert!(payload.get("connections").is_some());
        assert!(payload.get("description").is_none());
        assert!(payload.get("active").is_none());
        assert!(payload.get("settings").is_some());
    }

    // --- BUG-8 : fixture d'export workflow profondément imbriqué ----------

    /// Construit une valeur JSON imbriquée sur `depth` niveaux :
    /// `{"level": 0, "child": {"level": 1, "child": {...}}}` jusqu'à la feuille
    /// `{"level": depth}`. Une seule branche, pas de ramification, pour isoler
    /// la profondeur de récursion du parsing.
    fn deep_value(depth: usize) -> Value {
        let mut current = serde_json::json!({"level": depth});
        for i in (0..depth).rev() {
            current = serde_json::json!({"level": i, "child": current});
        }
        current
    }

    /// Construit un export de workflow n8n dont `settings.deep` porte
    /// `depth` niveaux d'imbrication. Les autres champs forment un export
    /// valide (whitelist de `create_payload`).
    fn deep_workflow_json(depth: usize) -> String {
        let workflow = serde_json::json!({
            "name": "deep-workflow",
            "nodes": [],
            "connections": {},
            "settings": {
                "deep": deep_value(depth),
            },
        });
        serde_json::to_string(&workflow).expect("sérialisation de la fixture")
    }

    #[test]
    fn test_deeply_nested_workflow_100_levels_parses_ok() {
        // Non-régression : avec `unbounded_depth`, un export profondément
        // imbriqué (100 niveaux) se parse sans panique et retourne Ok.
        let json = deep_workflow_json(100);
        let workflow: Value = serde_json::from_str(&json)
            .unwrap_or_else(|e| panic!("parsing du workflow à 100 niveaux a échoué : {e}"));
        assert!(workflow.is_object());
        let deep = workflow
            .get("settings")
            .and_then(|v| v.get("deep"))
            .expect("settings.deep doit être présent");
        assert_eq!(deep.get("level").and_then(|v| v.as_u64()), Some(0));
    }

    #[test]
    fn test_deeply_nested_workflow_100_levels_create_payload_ok() {
        // Le payload de création accepté par l'API publique doit aussi être
        // produit pour un export profondément imbriqué (100 niveaux).
        let json = deep_workflow_json(100);
        let workflow: Value = serde_json::from_str(&json).unwrap();
        let payload = create_payload(&workflow);
        assert_eq!(
            payload.get("name").and_then(|v| v.as_str()),
            Some("deep-workflow")
        );
        assert!(payload.get("settings").is_some());
        assert!(payload.get("description").is_none());
    }

    /// Construit itérativement un document JSON profondément imbriqué :
    /// `{"a":{"a":{...{"a":null}}}}` avec `depth` niveaux. Aucune récursion à
    /// la construction, donc pas de dépassement de pile pour le fixture.
    fn deep_json_text(depth: usize) -> String {
        let mut out = String::with_capacity(depth * 6 + 10);
        for _ in 0..depth {
            out.push_str("{\"a\":");
        }
        out.push_str("null");
        for _ in 0..depth {
            out.push('}');
        }
        out
    }

    #[test]
    fn test_deeply_nested_10000_levels_is_rejected_without_panic() {
        // Sans `unbounded_depth`, un document à 10 000 niveaux doit être rejeté
        // par une erreur de récursion (RecursionLimitExceeded) et ne doit pas
        // provoquer de dépassement de pile (panic).
        let json = deep_json_text(10_000);
        let result = parse_json_limited(&json, JSON_RECURSION_LIMIT);
        assert!(result.is_err(), "attendu une Err pour 10 000 niveaux");
        let err = result.unwrap_err();
        assert!(
            err.to_string().contains("recursion"),
            "erreur attendue de récursion, obtenu : {err:?}"
        );
    }

    #[test]
    fn test_create_payload_drops_all_server_reserved_fields() {
        // Les champs réservés au serveur ne doivent jamais traverser le POST
        // de création (schéma n8n additionalProperties: false).
        let workflow = serde_json::json!({
            "name": "Test",
            "nodes": [],
            "connections": {},
            "settings": {},
            "description": "drop me",
            "active": true,
            "triggerCount": 3,
            "shared": false,
            "staticData": {},
            "pinData": {},
        });
        let payload = create_payload(&workflow);
        assert_eq!(payload.get("name").and_then(|v| v.as_str()), Some("Test"));
        assert!(payload.get("description").is_none());
        assert!(payload.get("active").is_none());
        assert!(payload.get("triggerCount").is_none());
        assert!(payload.get("shared").is_none());
        // Les champs whitelistés sont conservés.
        assert!(payload.get("nodes").is_some());
        assert!(payload.get("connections").is_some());
        assert!(payload.get("settings").is_some());
        assert!(payload.get("staticData").is_some());
        assert!(payload.get("pinData").is_some());
    }

    #[test]
    fn test_export_filename_special_characters_sanitized() {
        // Espaces, slash, points, accents -> remplacés par des underscores.
        assert_eq!(
            export_filename("Mon/Workflow.Test", "1"),
            "Mon_Workflow_Test-1.json"
        );
        // Nom uniquement composé de caractères non sûrs -> fallback "workflow".
        assert_eq!(export_filename("   ", "2"), "workflow-2.json");
        // Unicode conservé si alphanumérique.
        assert_eq!(export_filename("Déjà Vu", "3"), "Déjà_Vu-3.json");
    }

    #[test]
    fn test_parse_export_id_edge_cases() {
        // Pas d'extension .json -> None.
        assert_eq!(parse_export_id("Meteo-42"), None);
        // Plusieurs tirets : l'id est le dernier segment après le dernier tiret.
        assert_eq!(
            parse_export_id("Mon-Workflow-42.json"),
            Some("42".to_string())
        );
        // Pas d'id numérique après le tiret -> None.
        assert_eq!(parse_export_id("Meteo-.json"), None);
        // Chemin avec répertoires (n8nPipelines/...).
        assert_eq!(
            parse_export_id("n8nPipelines/Mon-Workflow-42.json"),
            Some("42".to_string())
        );
    }

    #[test]
    fn test_workflow_keys_exhaustive_list() {
        // La whitelist est la source unique de vérité pour les champs envoyés
        // à n8n lors de la création. Elle doit contenir exactement les 9 champs
        // attendus, aucun de plus ni de moins.
        let expected: &[&str] = &[
            "name",
            "nodes",
            "connections",
            "settings",
            "staticData",
            "pinData",
            "nodeGroups",
            "projectId",
            "parentFolderId",
        ];
        assert_eq!(WORKFLOW_KEYS, expected);
        assert_eq!(WORKFLOW_KEYS.len(), 9);
    }

    #[test]
    fn test_export_path_is_canonical() {
        let root = PathBuf::from("/tmp/exports");
        let p = export_path(&root, "Mon Workflow", "42");
        assert_eq!(p, root.join("n8nPipelines").join("Mon_Workflow-42.json"));
        assert!(!p.as_os_str().is_empty());
    }

    #[test]
    fn test_load_export_reads_valid_workflow() {
        let tmpdir = tempfile::tempdir().unwrap();
        let root = tmpdir.path();
        std::fs::create_dir_all(root.join("n8nPipelines")).unwrap();
        std::fs::write(
            root.join("n8nPipelines/Meteo-42.json"),
            r#"{"name":"Meteo","nodes":[{"id":"1","type":"n8n-nodes-base.webhook"}]}"#,
        )
        .unwrap();

        let body = load_export(root, "n8nPipelines/Meteo-42.json").unwrap();
        assert_eq!(body.get("name").and_then(|v| v.as_str()), Some("Meteo"));
        assert!(body.get("nodes").is_some());

        // Fichier absent -> None.
        assert!(load_export(root, "n8nPipelines/missing.json").is_none());

        // JSON sans champ "nodes" -> pas un export de workflow -> None.
        std::fs::write(
            root.join("n8nPipelines/NotAWorkflow-1.json"),
            r#"{"name":"x"}"#,
        )
        .unwrap();
        assert!(load_export(root, "n8nPipelines/NotAWorkflow-1.json").is_none());
    }
}

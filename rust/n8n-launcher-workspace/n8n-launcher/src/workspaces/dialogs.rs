//! What the forms collect, not how they looked.
//! Port de `src/n8n_launcher/workspaces/dialogs.rs`.

pub struct CreatePlan {
    pub name: String,
    pub managed: bool,
}

pub fn fresh_managed_db_config() -> crate::core::models::DbConfig {
    crate::core::models::DbConfig::new(crate::core::models::DbMode::MANAGED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_plan_default_fields() {
        let plan = CreatePlan {
            name: "mon-ws".to_string(),
            managed: true,
        };
        assert_eq!(plan.name, "mon-ws");
        assert!(plan.managed);
    }

    #[test]
    fn test_create_plan_unmanaged() {
        let plan = CreatePlan {
            name: "ws".to_string(),
            managed: false,
        };
        assert!(!plan.managed);
    }

    #[test]
    fn test_fresh_managed_db_config_is_managed() {
        let cfg = fresh_managed_db_config();
        assert_eq!(cfg.mode, crate::core::models::DbMode::MANAGED);
    }
}

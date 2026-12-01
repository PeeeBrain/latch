pub mod access;
pub mod alias;
pub mod coordinator;
pub mod entries;
pub mod provision;
pub mod rotate;
pub mod search;
pub mod storage;
pub mod totp;
pub mod workspace;

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const SESSION_TIMEOUT_SECS: u64 = 30 * 60;

/// The Vault version every write produces. Version 3 added Custom Fields.
pub const VAULT_VERSION: &str = "3";

/// A Credential. Username and password are optional (empty when absent), but
/// a saved Credential always has a password or at least one Custom Field.
#[derive(Debug, Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub username: String,
    pub password: String,
    pub url: Option<String>,
    pub icon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias_provider_id: Option<String>,
    /// Custom Fields in the order they were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<CustomField>,
}

/// A labeled, single-line secret on a Credential, such as an access token.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CustomField {
    pub label: String,
    pub value: String,
}

impl std::fmt::Debug for CustomField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomField")
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// What Browse shows for a Credential. It never holds a secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryPreview {
    pub id: String,
    pub title: String,
    pub username: String,
    #[serde(default)]
    pub url: Option<String>,
    pub icon_url: Option<String>,
    pub has_totp: bool,
    /// Whether Enter has a password to copy. The password stays in the Workspace.
    #[serde(default)]
    pub has_password: bool,
    /// Custom Field labels, in order. Values stay in the Workspace.
    #[serde(default)]
    pub field_labels: Vec<String>,
}

impl From<&Entry> for EntryPreview {
    fn from(entry: &Entry) -> Self {
        EntryPreview {
            id: entry.id.clone(),
            title: entry.title.clone(),
            username: entry.username.clone(),
            url: entry.url.clone(),
            icon_url: entry.icon_url.clone(),
            has_totp: entry.totp_secret.is_some(),
            has_password: !entry.password.is_empty(),
            field_labels: entry
                .fields
                .iter()
                .map(|field| field.label.clone())
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EncryptedVault {
    pub version: String,
    pub kdf: String,
    pub salt: String,
    pub data: crate::crypto::aead::EncryptedData,
}

#[derive(Debug, Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AliasConfig {
    pub provider_id: String,
    pub api_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VaultData {
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub alias_configs: Vec<AliasConfig>,
    #[serde(default)]
    pub default_provider_id: Option<String>,
}

impl VaultData {
    pub fn from_workspace(workspace: &workspace::Workspace) -> Self {
        Self {
            entries: workspace.credentials.clone(),
            alias_configs: workspace.alias_configs.clone(),
            default_provider_id: workspace.default_provider_id.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AliasConfig, Entry, VaultData};

    #[test]
    fn alias_configs_round_trip_through_the_vault_data_schema() {
        let vault_data = VaultData {
            entries: Vec::new(),
            alias_configs: vec![AliasConfig {
                provider_id: "simplelogin".to_string(),
                api_token: "sl-token".to_string(),
                description: Some("Personal".to_string()),
            }],
            default_provider_id: Some("simplelogin".to_string()),
        };

        let json = serde_json::to_string(&vault_data).unwrap();
        let parsed: VaultData = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.alias_configs[0].provider_id, "simplelogin");
        assert_eq!(parsed.alias_configs[0].api_token, "sl-token");
        assert_eq!(parsed.default_provider_id.as_deref(), Some("simplelogin"));
    }

    #[test]
    fn vaults_without_alias_configs_still_parse() {
        let legacy = r#"{"entries":[]}"#;
        let parsed: VaultData = serde_json::from_str(legacy).unwrap();

        assert!(parsed.alias_configs.is_empty());
        assert!(parsed.default_provider_id.is_none());
    }

    #[test]
    fn custom_fields_round_trip_and_credentials_without_them_still_parse() {
        let json = r#"{"entries":[{"id":"1","title":"Hugging Face","username":"","password":"","url":null,"icon_url":null,"fields":[{"label":"Read token","value":"hf_read"},{"label":"Write token","value":"hf_write"}]}]}"#;
        let original: VaultData = serde_json::from_str(json).unwrap();
        let parsed: VaultData =
            serde_json::from_str(&serde_json::to_string(&original).unwrap()).unwrap();
        let fields = &parsed.entries[0].fields;
        assert_eq!(fields.len(), 2);
        assert_eq!(
            (fields[0].label.as_str(), fields[0].value.as_str()),
            ("Read token", "hf_read")
        );
        assert_eq!(
            (fields[1].label.as_str(), fields[1].value.as_str()),
            ("Write token", "hf_write")
        );
        assert!(!format!("{:?}", fields[0]).contains("hf_read"));

        let legacy = r#"{"id":"2","title":"Legacy","username":"user","password":"secret","url":null,"icon_url":null}"#;
        let credential: Entry = serde_json::from_str(legacy).unwrap();
        assert!(credential.fields.is_empty());
        assert_eq!(serde_json::to_string(&credential).unwrap(), legacy);
    }

    #[test]
    fn credential_secrets_are_zeroized_in_place() {
        use zeroize::Zeroize;

        let mut entry = Entry {
            id: "1".to_string(),
            title: "Example".to_string(),
            username: "user".to_string(),
            password: "secret".to_string(),
            url: None,
            icon_url: None,
            totp_secret: Some("JBSWY3DPEHPK3PXP".to_string()),
            alias_provider_id: None,
            fields: vec![super::CustomField {
                label: "Token".to_string(),
                value: "hf_secret".to_string(),
            }],
        };
        let mut field = entry.fields[0].clone();

        field.zeroize();
        entry.zeroize();

        assert!(field.value.is_empty());
        assert!(entry.password.is_empty());
        assert!(entry.totp_secret.is_none());
        assert!(entry.fields.is_empty());
    }

    #[test]
    fn credential_alias_provider_id_round_trips_and_remains_optional() {
        let json = r#"{"id":"1","title":"Example","username":"user","password":"secret","url":null,"icon_url":null,"alias_provider_id":"simplelogin"}"#;
        let credential: Entry = serde_json::from_str(json).unwrap();

        assert_eq!(credential.alias_provider_id.as_deref(), Some("simplelogin"));
        assert_eq!(
            serde_json::to_value(&credential).unwrap()["alias_provider_id"],
            "simplelogin"
        );

        let legacy = r#"{"id":"2","title":"Legacy","username":"user","password":"secret","url":null,"icon_url":null}"#;
        assert!(serde_json::from_str::<Entry>(legacy)
            .unwrap()
            .alias_provider_id
            .is_none());
    }

    #[test]
    fn credential_totp_secret_round_trips_and_remains_optional() {
        let json = r#"{"id":"1","title":"Example","username":"user","password":"secret","url":null,"icon_url":null,"totp_secret":"JBSWY3DPEHPK3PXP"}"#;
        let credential: Entry = serde_json::from_str(json).unwrap();

        assert_eq!(credential.totp_secret.as_deref(), Some("JBSWY3DPEHPK3PXP"));
        assert_eq!(
            serde_json::to_value(&credential).unwrap()["totp_secret"],
            "JBSWY3DPEHPK3PXP"
        );

        let legacy = r#"{"id":"2","title":"Legacy","username":"user","password":"secret","url":null,"icon_url":null}"#;
        assert!(serde_json::from_str::<Entry>(legacy)
            .unwrap()
            .totp_secret
            .is_none());
    }
}

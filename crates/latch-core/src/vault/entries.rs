use super::{storage::VaultStorage, workspace::Workspace, Entry};
use std::collections::HashSet;
use zeroize::Zeroizing;

pub fn add(
    workspace: &mut Workspace,
    storage: &VaultStorage,
    mut entry: Entry,
) -> Result<(), String> {
    workspace.check_session()?;
    validate(&mut entry)?;
    if workspace
        .credentials
        .iter()
        .any(|stored| stored.id == entry.id)
    {
        return Err("Credential already exists".into());
    }
    workspace.refresh();
    workspace.credentials.push(entry);
    if let Err(error) = workspace.persist(storage) {
        workspace.credentials.pop();
        return Err(error);
    }
    Ok(())
}

pub fn get_full(workspace: &mut Workspace, id: &str) -> Result<Entry, String> {
    workspace.check_and_refresh()?;
    workspace
        .credentials
        .iter()
        .find(|e| e.id == id)
        .cloned()
        .ok_or_else(|| format!("Credential '{}' not found", id))
}

pub fn update(
    workspace: &mut Workspace,
    storage: &VaultStorage,
    mut entry: Entry,
) -> Result<(), String> {
    workspace.check_and_refresh()?;
    let idx = workspace
        .credentials
        .iter()
        .position(|e| e.id == entry.id)
        .ok_or_else(|| format!("Credential '{}' not found", entry.id))?;

    match entry.totp_secret.as_deref() {
        None => entry.totp_secret = workspace.credentials[idx].totp_secret.clone(),
        Some("") => entry.totp_secret = None,
        Some(_) => {}
    }
    validate(&mut entry)?;
    let previous = std::mem::replace(&mut workspace.credentials[idx], entry);
    if let Err(error) = workspace.persist(storage) {
        workspace.credentials[idx] = previous;
        return Err(error);
    }
    Ok(())
}

pub fn delete(workspace: &mut Workspace, storage: &VaultStorage, id: &str) -> Result<(), String> {
    workspace.check_and_refresh()?;
    let index = workspace
        .credentials
        .iter()
        .position(|entry| entry.id == id)
        .ok_or("Credential not found")?;
    let previous = workspace.credentials.remove(index);
    if let Err(error) = workspace.persist(storage) {
        workspace.credentials.insert(index, previous);
        return Err(error);
    }
    Ok(())
}

/// Checks a Credential before it is saved, and normalizes what it may: a
/// blank username or password becomes empty, labels and the website trimmed.
fn validate(entry: &mut Entry) -> Result<(), String> {
    if entry.title.trim().is_empty() || entry.title.len() > 256 {
        return Err("Title is required and must be at most 256 bytes".into());
    }
    for (name, value, limit) in [
        ("Username", &mut entry.username, 256),
        ("Password", &mut entry.password, 1024),
    ] {
        if value.len() > limit {
            return Err(format!("{name} must be at most {limit} bytes"));
        }
        if value.trim().is_empty() {
            value.clear();
        }
    }
    if entry.password.is_empty() && entry.fields.is_empty() {
        return Err("Add a password or a custom field".into());
    }
    let mut labels = HashSet::with_capacity(entry.fields.len());
    for field in &mut entry.fields {
        let label = field.label.trim();
        if label.is_empty() || label.len() > 64 {
            return Err("Field labels are required and must be at most 64 bytes".into());
        }
        if !labels.insert(unicase::UniCase::new(label).to_folded_case()) {
            return Err(format!("Two fields are labeled \"{label}\""));
        }
        if field.value.trim().is_empty() || field.value.len() > 4096 {
            return Err(format!(
                "{label} is required and must be at most 4096 bytes"
            ));
        }
        if field.value.contains(['\n', '\r']) {
            return Err(format!("{label} must be a single line"));
        }
        field.label = label.to_owned();
    }
    if entry.id.is_empty() || entry.id.len() > 256 {
        return Err("Invalid credential ID".into());
    }
    if let Some(value) = entry
        .url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let parsed = match url::Url::parse(value) {
            Err(url::ParseError::RelativeUrlWithoutBase)
                if !value.split_once(['/', '\\']).is_some_and(|(prefix, _)| {
                    prefix.eq_ignore_ascii_case("http") || prefix.eq_ignore_ascii_case("https")
                }) =>
            {
                url::Url::parse(&format!("https://{value}"))
            }
            result => result,
        }
        .map_err(|_| "Enter a website such as example.com or https://example.com.")?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err("Website must use HTTP or HTTPS.".into());
        }
        entry.url = Some(parsed.into());
    } else {
        entry.url = None;
    }
    if let Some(secret) = entry
        .totp_secret
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        entry.totp_secret = Some(super::totp::extract_secret(secret)?);
    }
    Ok(())
}

pub fn get_field(workspace: &mut Workspace, id: &str, field: &str) -> Result<String, String> {
    workspace.check_and_refresh()?;
    let entry = workspace
        .credentials
        .iter()
        .find(|e| e.id == id)
        .ok_or("Credential not found".to_string())?;
    match field {
        "title" => Ok(entry.title.clone()),
        "username" => Ok(entry.username.clone()),
        "password" => Ok(entry.password.clone()),
        _ => Err("Field not found".to_string()),
    }
}

/// Reads one Custom Field's value, for copying through ClipboardGuard.
pub fn get_custom_field(
    workspace: &mut Workspace,
    id: &str,
    label: &str,
) -> Result<Zeroizing<String>, String> {
    workspace.check_and_refresh()?;
    workspace
        .credentials
        .iter()
        .find(|entry| entry.id == id)
        .ok_or("Credential not found")?
        .fields
        .iter()
        .find(|field| field.label == label)
        .map(|field| Zeroizing::new(field.value.clone()))
        .ok_or_else(|| "Field not found".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::aead::EncryptedData;
    use crate::vault::EncryptedVault;
    use std::time::{Duration, SystemTime};

    fn unlocked_workspace() -> Workspace {
        let mut workspace = Workspace::new();
        workspace.credentials.push(Entry {
            id: "entry-1".to_string(),
            title: "Example".to_string(),
            username: "user".to_string(),
            password: "secret".to_string(),
            url: None,
            icon_url: None,
            totp_secret: None,
            alias_provider_id: None,
            fields: Vec::new(),
        });
        workspace.start([7u8; 32]);
        workspace
    }

    fn test_storage() -> (VaultStorage, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let storage = VaultStorage {
            path: dir.path().join("vault.enc"),
        };
        storage
            .write(&EncryptedVault {
                version: "1".to_string(),
                kdf: "argon2".to_string(),
                salt: "00".to_string(),
                data: EncryptedData {
                    nonce: "00".to_string(),
                    ciphertext: "00".to_string(),
                },
            })
            .unwrap();
        (storage, dir)
    }

    fn replacement(totp_secret: Option<&str>) -> Entry {
        Entry {
            id: "entry-1".to_string(),
            title: "Renamed".to_string(),
            username: "user".to_string(),
            password: "new-secret".to_string(),
            url: None,
            icon_url: None,
            totp_secret: totp_secret.map(str::to_string),
            alias_provider_id: None,
            fields: Vec::new(),
        }
    }

    #[test]
    fn website_addresses_are_normalized_on_create_and_rename() {
        for (website, expected) in [
            ("zara.com", Some("https://zara.com/")),
            (
                "http.example.com/login",
                Some("https://http.example.com/login"),
            ),
            (
                " zara.com/login?next=%2Faccount ",
                Some("https://zara.com/login?next=%2Faccount"),
            ),
            (
                "https://example.com/login",
                Some("https://example.com/login"),
            ),
            (
                "http://localhost:8080/login",
                Some("http://localhost:8080/login"),
            ),
            ("", None),
            ("   ", None),
        ] {
            for editing in [true, false] {
                let (storage, _directory) = test_storage();
                let mut workspace = unlocked_workspace();
                // Older vaults can contain a website without a scheme.
                workspace.credentials[0].url = Some(website.into());
                workspace.persist(&storage).unwrap();
                let mut credential = workspace.credentials[0].clone();
                credential.title = "Zara1".into();
                if editing {
                    update(&mut workspace, &storage, credential).unwrap();
                } else {
                    credential.id = "new-credential".into();
                    add(&mut workspace, &storage, credential).unwrap();
                }
                workspace.lock();
                super::super::access::access(&storage, &mut workspace, &[7; 32]).unwrap();
                let saved = workspace
                    .credentials
                    .iter()
                    .find(|credential| credential.title == "Zara1")
                    .unwrap();
                assert_eq!(
                    saved.url.as_deref(),
                    expected,
                    "{website:?}, editing={editing}"
                );
                assert_eq!(saved.username, "user");
                assert_eq!(saved.password, "secret");
                assert_eq!(workspace.credentials.len(), if editing { 1 } else { 2 });
            }
        }
    }

    #[test]
    fn update_preserves_a_stored_totp_secret_when_the_replacement_omits_it() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        workspace.credentials[0].totp_secret = Some("JBSWY3DPEHPK3PXP".to_string());

        update(&mut workspace, &storage, replacement(None)).unwrap();

        assert_eq!(workspace.credentials[0].title, "Renamed");
        assert_eq!(
            workspace.credentials[0].totp_secret.as_deref(),
            Some("JBSWY3DPEHPK3PXP")
        );
    }

    #[test]
    fn update_replaces_the_stored_totp_secret_when_a_new_one_is_provided() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        workspace.credentials[0].totp_secret = Some("OLD".to_string());

        update(
            &mut workspace,
            &storage,
            replacement(Some("GEZDGNBVGY3TQOJQ")),
        )
        .unwrap();

        assert_eq!(
            workspace.credentials[0].totp_secret.as_deref(),
            Some("GEZDGNBVGY3TQOJQ")
        );
    }

    #[test]
    fn update_replaces_the_stored_alias_provider_id() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        workspace.credentials[0].alias_provider_id = Some("simplelogin".to_string());

        update(&mut workspace, &storage, replacement(None)).unwrap();

        assert_eq!(workspace.credentials[0].alias_provider_id, None);
    }

    #[test]
    fn update_clears_the_stored_totp_secret_when_an_empty_value_is_provided() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        workspace.credentials[0].totp_secret = Some("JBSWY3DPEHPK3PXP".to_string());

        update(&mut workspace, &storage, replacement(Some(""))).unwrap();

        assert_eq!(workspace.credentials[0].totp_secret, None);
    }

    fn field(label: &str, value: &str) -> crate::vault::CustomField {
        crate::vault::CustomField {
            label: label.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_credential_needs_a_password_or_a_custom_field() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        let mut neither = replacement(None);
        neither.id = "token".into();
        neither.username = " ".into();
        neither.password = "  ".into();
        assert_eq!(
            add(&mut workspace, &storage, neither.clone()).unwrap_err(),
            "Add a password or a custom field"
        );

        let mut token = neither;
        token.fields.push(field("  Access token ", "expo_abc"));
        add(&mut workspace, &storage, token).unwrap();
        workspace.lock();
        super::super::access::access(&storage, &mut workspace, &[7; 32]).unwrap();
        let saved = get_full(&mut workspace, "token").unwrap();
        assert_eq!((saved.username.as_str(), saved.password.as_str()), ("", ""));
        assert_eq!(saved.fields[0].label, "Access token");
        assert_eq!(
            get_custom_field(&mut workspace, "token", "Access token")
                .unwrap()
                .as_str(),
            "expo_abc"
        );
        assert!(get_custom_field(&mut workspace, "token", "Missing").is_err());
    }

    #[test]
    fn invalid_custom_fields_are_rejected() {
        let long_label = "l".repeat(65);
        let long_value = "v".repeat(4097);
        for fields in [
            vec![field(" ", "value")],
            vec![field(&long_label, "value")],
            vec![field("Token", "")],
            vec![field("Token", "   ")],
            vec![field("Token", &long_value)],
            vec![field("Token", "line one\nline two")],
            vec![field("Token", "line one\rline two")],
            vec![field("Token", "a"), field(" token ", "b")],
            vec![field("Σ", "a"), field("ς", "b")],
            vec![field("Fuß", "a"), field("FUẞ", "b")],
        ] {
            let (storage, _dir) = test_storage();
            let mut workspace = unlocked_workspace();
            let mut credential = replacement(None);
            credential.fields = fields;
            assert!(update(&mut workspace, &storage, credential).is_err());
            assert!(workspace.credentials[0].fields.is_empty());
        }

        // Blank slots still respect their byte caps before becoming empty.
        for (username, password) in [
            (" ".repeat(257), String::new()),
            (String::new(), " ".repeat(1025)),
        ] {
            let (storage, _dir) = test_storage();
            let mut workspace = unlocked_workspace();
            let mut credential = replacement(None);
            credential.fields = vec![field("Token", "value")];
            (credential.username, credential.password) = (username, password);
            assert!(update(&mut workspace, &storage, credential).is_err());
        }

        // Distinct under Unicode case folding, so both may be kept.
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        let mut credential = replacement(None);
        credential.fields = vec![field("I", "a"), field("ı", "b")];
        update(&mut workspace, &storage, credential).unwrap();
    }

    #[test]
    fn update_replaces_the_stored_custom_fields() {
        let (storage, _dir) = test_storage();
        let mut workspace = unlocked_workspace();
        workspace.credentials[0].fields = vec![field("Old", "1"), field("Kept", "2")];

        let mut credential = replacement(None);
        credential.fields = vec![field("Kept", "changed"), field("New", "3")];
        update(&mut workspace, &storage, credential).unwrap();
        workspace.lock();
        super::super::access::access(&storage, &mut workspace, &[7; 32]).unwrap();

        let fields: Vec<_> = workspace.credentials[0]
            .fields
            .iter()
            .map(|field| (field.label.as_str(), field.value.as_str()))
            .collect();
        assert_eq!(fields, [("Kept", "changed"), ("New", "3")]);
    }

    #[test]
    fn get_full_rejects_expired_session() {
        let mut workspace = unlocked_workspace();
        workspace.start_at(
            [7; 32],
            SystemTime::now() - Duration::from_secs(super::super::SESSION_TIMEOUT_SECS + 1),
        );

        let result = get_full(&mut workspace, "entry-1");

        assert_eq!(result.unwrap_err(), "Session expired");
        assert!(!workspace.is_unlocked());
        assert!(workspace.credentials.is_empty());
    }

    #[test]
    fn rejected_or_failed_edits_preserve_memory_and_disk() {
        let (storage, directory) = test_storage();
        let original = std::fs::read(&storage.path).unwrap();
        let mut workspace = unlocked_workspace();
        let mut invalid = replacement(None);
        invalid.title.clear();
        assert!(update(&mut workspace, &storage, invalid).is_err());
        assert_eq!(workspace.credentials[0].title, "Example");
        assert_eq!(std::fs::read(&storage.path).unwrap(), original);
        for website in [
            "http//example.com",
            "https//example.com",
            "HTTP//example.com",
            "https/example.com",
            r"HTTPS\example.com",
            "not a website",
            "https://",
            "javascript:alert(1)",
            "data:text/plain,password",
            "mailto:person@example.com",
            "file:///tmp/credential",
            "ftp://example.com",
        ] {
            let mut invalid = replacement(None);
            invalid.url = Some(website.into());
            assert!(
                update(&mut workspace, &storage, invalid.clone()).is_err(),
                "{website}"
            );
            invalid.id = "new-credential".into();
            assert!(add(&mut workspace, &storage, invalid).is_err(), "{website}");
            assert_eq!(workspace.credentials.len(), 1);
            assert_eq!(workspace.credentials[0].title, "Example");
            assert_eq!(workspace.credentials[0].url, None);
            assert_eq!(std::fs::read(&storage.path).unwrap(), original);
        }
        let inaccessible = VaultStorage {
            path: directory.path().to_path_buf(),
        };
        assert!(update(&mut workspace, &inaccessible, replacement(None)).is_err());
        assert_eq!(workspace.credentials[0].title, "Example");
        assert!(delete(&mut workspace, &inaccessible, "entry-1").is_err());
        assert_eq!(workspace.credentials.len(), 1);
        let mut extra = replacement(None);
        extra.id = "entry-2".into();
        assert!(add(&mut workspace, &inaccessible, extra).is_err());
        assert_eq!(workspace.credentials.len(), 1);
    }
}

use super::{workspace::Workspace, EntryPreview};
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use std::cmp::Reverse;

pub fn search(workspace: &mut Workspace, query: &str) -> Result<Vec<EntryPreview>, String> {
    workspace.check_and_refresh()?;

    let matcher = SkimMatcherV2::default();
    let mut scored: Vec<(i64, EntryPreview)> = workspace
        .credentials
        .iter()
        .filter_map(|entry| {
            if query.is_empty() {
                return Some((0, entry.into()));
            }
            let t = matcher.fuzzy_match(&entry.title, query).unwrap_or(0);
            let u = matcher.fuzzy_match(&entry.username, query).unwrap_or(0);
            let best = t.max(u);
            if best > 0 {
                Some((best, entry.into()))
            } else {
                None
            }
        })
        .collect();

    scored.sort_by_key(|entry| Reverse(entry.0));
    Ok(scored.into_iter().map(|(_, p)| p).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Entry;

    fn workspace_with(entry: Entry) -> Workspace {
        let mut workspace = Workspace::new();
        workspace.credentials.push(entry);
        workspace.start([1u8; 32]);
        workspace
    }

    fn entry(totp_secret: Option<String>) -> Entry {
        Entry {
            id: "entry-1".to_string(),
            title: "Example".to_string(),
            username: "user".to_string(),
            password: "secret".to_string(),
            url: None,
            icon_url: None,
            totp_secret,
            alias_provider_id: None,
            fields: Vec::new(),
        }
    }

    #[test]
    fn preview_exposes_totp_presence_without_the_secret() {
        let mut credential = entry(Some("GEZDGNBVGY3TQOJQ".to_string()));
        credential.url = Some("https://example.com/login".into());
        credential.fields.push(crate::vault::CustomField {
            label: "Access token".into(),
            value: "hf_token_value".into(),
        });
        let mut workspace = workspace_with(credential);

        let results = search(&mut workspace, "").unwrap();

        assert_eq!(results.len(), 1);
        assert!(results[0].has_totp);
        assert_eq!(results[0].url.as_deref(), Some("https://example.com/login"));
        let json = serde_json::to_string(&results[0]).unwrap();
        assert!(!json.contains("GEZDGNBVGY3TQOJQ"));
        assert!(!json.contains("totp_secret"));
        assert_eq!(results[0].field_labels, ["Access token"]);
        assert!(results[0].has_password);
        assert!(!json.contains("hf_token_value"));
        assert_eq!(search(&mut workspace, "Access").unwrap().len(), 0);
        assert_eq!(search(&mut workspace, "E").unwrap().len(), 1);
    }

    #[test]
    fn preview_marks_missing_totp() {
        let mut workspace = workspace_with(entry(None));

        let results = search(&mut workspace, "").unwrap();

        assert!(!results[0].has_totp);
    }
}

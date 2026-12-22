//! building a page's json and writing it to disk, for the editor, page creation and import.

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// A page holding `items`, or one empty text snippet when there are none.
/// `updated_at` is an rfc 3339 timestamp.
pub fn page_json(
    id: &str,
    title: &str,
    tags: &[String],
    updated_at: Option<&str>,
    mut items: Vec<Value>,
) -> Value {
    if items.is_empty() {
        items.push(json!({ "__type": "textSnippet", "string": "" }));
    }
    let mut page = json!({
        "uid": { "uuid": id },
        "pageType": { "title": title },
        "children": { "items": items }
    });
    if !tags.is_empty() {
        page["tags"] = json!(tags);
    }
    if let Some(updated_at) = updated_at {
        page["editTime"] = json!({ "time": { "dateAndTimeString": updated_at } });
    }
    page
}

/// Writes `page` to `path` atomically: a temporary file in the same directory
/// is synced and renamed over the target, so a crash or a full disk leaves the
/// old file as it was. The target keeps its permissions.
pub fn write_page(path: &Path, page: &Value) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(page).context("failed to serialize page")?;
    let dir = path.parent().context("page path has no parent directory")?;

    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // a new page gets what the umask leaves, not tempfile's 0600
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut tmp = builder
        .tempfile_in(dir)
        .with_context(|| format!("failed to create temp file in {}", dir.display()))?;
    if let Ok(existing) = fs::metadata(path) {
        tmp.as_file()
            .set_permissions(existing.permissions())
            .with_context(|| format!("failed to set permissions for {}", path.display()))?;
    }
    tmp.write_all(&bytes)
        .with_context(|| format!("failed to write temp file for {}", path.display()))?;
    tmp.as_file()
        .sync_all()
        .with_context(|| format!("failed to fsync temp file for {}", path.display()))?;
    tmp.persist(path)
        .with_context(|| format!("failed to persist temp file to {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TestDir;

    #[cfg(unix)]
    #[test]
    fn write_page_keeps_the_permissions_a_plain_write_would_give() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let dir = TestDir::new();
        let plain = dir.join("plain");
        fs::write(&plain, "").unwrap();

        let path = dir.join("p.lepiter");
        write_page(&path, &json!({})).unwrap();
        assert_eq!(mode(&path), mode(&plain));

        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        write_page(&path, &json!({"a": 1})).unwrap();
        assert_eq!(mode(&path), 0o640);
    }

    #[test]
    fn a_failed_write_leaves_no_file_behind() {
        let dir = TestDir::new();
        // a directory in place of the page makes the rename fail
        let path = dir.join("p.lepiter");
        fs::create_dir(&path).unwrap();
        assert!(write_page(&path, &json!({})).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}

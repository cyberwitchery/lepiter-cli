use std::io;
use std::path::Path;

use serde_json::Value;

use crate::model::ParseIssue;

/// What a knowledge base's `lepiter.properties` says about it. A field the
/// file does not give, or gives as something other than a string, is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KbProperties {
    /// Name of the knowledge base (`databaseName`).
    pub name: Option<String>,
    /// Uuid of the knowledge base.
    pub uuid: Option<String>,
    /// Schema version.
    pub schema: Option<String>,
    /// Id of the table-of-contents page (`tableOfContents`), as written.
    pub table_of_contents: Option<String>,
}

impl KbProperties {
    /// reads the properties of the knowledge base at `root`. a missing file is
    /// no issue; one that cannot be read or parsed is, and reads as empty.
    pub(crate) fn read(root: &Path) -> (Self, Option<ParseIssue>) {
        let path = root.join("lepiter.properties");
        let parsed = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .map_err(|err| format!("failed to decode properties: {err}")),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Default::default(),
            Err(err) => Err(format!("failed to read properties: {err}")),
        };
        match parsed {
            Ok(raw) => {
                let field = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_string);
                let properties = Self {
                    name: field("databaseName"),
                    uuid: field("uuid"),
                    schema: field("schema"),
                    table_of_contents: field("tableOfContents"),
                };
                (properties, None)
            }
            Err(message) => (Self::default(), Some(ParseIssue { path, message })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::fs;

    #[test]
    fn a_missing_file_is_empty_and_no_issue() {
        let (properties, issue) = KbProperties::read(&TestDir::new());
        assert_eq!(properties, KbProperties::default());
        assert!(issue.is_none());
    }

    #[test]
    fn reads_the_string_fields() {
        let dir = TestDir::new();
        fs::write(
            dir.join("lepiter.properties"),
            br#"{"databaseName":"kb","tableOfContents":"toc-id","schema":4.1}"#,
        )
        .unwrap();
        let (properties, issue) = KbProperties::read(&dir);
        assert_eq!(properties.name.as_deref(), Some("kb"));
        assert_eq!(properties.table_of_contents.as_deref(), Some("toc-id"));
        assert_eq!(properties.schema, None);
        assert!(issue.is_none());
    }

    #[test]
    fn a_malformed_or_unreadable_file_is_an_issue() {
        let malformed = TestDir::new();
        fs::write(malformed.join("lepiter.properties"), b"{not valid json").unwrap();
        let unreadable = TestDir::new();
        // a directory in place of the file fails with something other than NotFound
        fs::create_dir(unreadable.join("lepiter.properties")).unwrap();
        for dir in [malformed, unreadable] {
            let (properties, issue) = KbProperties::read(&dir);
            assert_eq!(properties, KbProperties::default());
            assert_eq!(issue.unwrap().path, dir.join("lepiter.properties"));
        }
    }
}

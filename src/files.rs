//! The JSON files in the data directory. Version 1 can read them too.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use axum::http::StatusCode;
use serde_json::{Map, Value};

use crate::error::{Error, Result};

/// Replace a file in one step. The content is flushed to the disk before the
/// rename, so a crash or power cut leaves either the old or the new file.
pub fn replace(path: &Path, content: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let mut file = File::create(&tmp)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

pub fn write_json(path: &Path, data: &Map<String, Value>) -> io::Result<()> {
    let content = serde_json::to_string_pretty(data).expect("a JSON value can be written");
    replace(path, &content)
}

/// JavaScript can write half of an emoji as `\ud83d`, for example if a browser
/// cuts a name at 32 characters. Rust refuses that, so take these halves out.
fn without_lone_surrogates(json: &str) -> String {
    let unit = |text: &str| {
        let hex = text.strip_prefix("\\u")?.get(..4)?;
        u16::from_str_radix(hex, 16).ok()
    };
    let mut result = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(start) = rest.find('\\') {
        result.push_str(&rest[..start]);
        rest = &rest[start..];
        let length = match (unit(rest), rest.get(6..).and_then(unit)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                rest = &rest[6..];
                continue;
            }
            (Some(_), _) => 6,
            // The escaped character can be a backslash
            (None, _) => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        result.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    result + rest
}

/// Also accepts a byte order mark, as some Windows programs write it.
pub fn parse_json(content: &[u8]) -> serde_json::Result<Value> {
    let content = content.strip_prefix(b"\xef\xbb\xbf").unwrap_or(content);
    let content = String::from_utf8_lossy(content);
    serde_json::from_str(&content)
        .or_else(|e| serde_json::from_str(&without_lone_surrogates(&content)).map_err(|_| e))
}

/// Read a JSON object. Returns `None` if the file doesn't exist and an error if
/// it is damaged, so nobody mistakes a damaged file for an empty one.
pub fn read_json(
    path: &Path,
    is_valid: impl FnOnce(&Map<String, Value>) -> bool,
) -> Result<Option<Map<String, Value>>> {
    let content = match fs::read(path) {
        Ok(content) => content,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match parse_json(&content) {
        Ok(Value::Object(data)) if is_valid(&data) => Ok(Some(data)),
        _ => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Err(Error::User(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
                    "The file {name} is damaged and was not changed. Repair it or restore a backup."
                ),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_halves_of_emojis() {
        let read = |text: &str| parse_json(text.as_bytes()).unwrap();
        assert_eq!(read(r#"["a\ud83d"]"#), json!(["a"]));
        assert_eq!(
            read(r#"["\ude00\ud83d\ude00\u00fc\ud83d"]"#),
            json!(["😀ü"])
        );
        assert_eq!(
            read(r#"["\\ud83d\ud83d", "ü\n\\"]"#),
            json!(["\\ud83d", "ü\n\\"])
        );
        assert!(parse_json(br#"["\ud83d"#).is_err());
        assert!(parse_json(br#"["\"#).is_err());
    }
}

//! Shared JSON envelope serialization/validation and stale-digest formatting for
//! map, road, and collision operation lists.

use serde::de::DeserializeOwned;
use serde::Serialize;

/// Envelope-level failures shared across operation-list parsers.
pub(crate) enum EnvelopeError {
    Json(String, serde_json::Error),
    Format(String, String),
    Schema(String, u64),
}

/// Serialize an operation list with a trailing newline.
pub(crate) fn write_envelope<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    Ok(text)
}

/// Validate `format` and `schema` on a JSON operation list before deserializing `T`.
pub(crate) fn parse_envelope<T: DeserializeOwned>(
    bytes: &[u8],
    shown: &str,
    expected_format: &str,
    expected_schema: u32,
) -> Result<T, EnvelopeError> {
    let json = |e| EnvelopeError::Json(shown.to_string(), e);
    let top: serde_json::Value = serde_json::from_slice(bytes).map_err(json)?;
    let format = top.get("format").and_then(|f| f.as_str()).unwrap_or("");
    if format != expected_format {
        return Err(EnvelopeError::Format(shown.to_string(), format.to_string()));
    }
    let schema = top.get("schema").and_then(serde_json::Value::as_u64);
    if schema != Some(u64::from(expected_schema)) {
        return Err(EnvelopeError::Schema(
            shown.to_string(),
            schema.unwrap_or(0),
        ));
    }
    serde_json::from_value(top).map_err(json)
}

/// Format the stale-digest refusal message shared by map and road operation errors.
pub(crate) fn format_stale(name: &str, at: &str, expects: &str, found: &str) -> String {
    format!(
        "{name} of `{at}`: the source is not as the operation expects it, so it was edited since the operation was made: \
         take back what was done after it first (it expects the digest {expects}, and the source has {found})"
    )
}

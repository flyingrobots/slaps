//! Readiness of a local precedence graph.
#![forbid(unsafe_code)]

/// Local plan awaiting validation.
#[derive(serde::Deserialize)]
pub struct Plan {}

/// Compute ready identifiers.
///
/// # Errors
/// Returns an error if the plan cannot be validated.
pub fn ready(_plan: &Plan) -> Result<Vec<&str>, &'static str> {
    Err("frontier not implemented")
}

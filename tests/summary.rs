//! A private summary can only bind to its own declared schema identity.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "invalid test fixtures fail loudly")]

#[path = "../src/generated.rs"]
pub mod generated;

use parley_vous::bridge::DeclaredType;
use serde_json::Value;

fn accepts(id: &str, version: &str, schema: &Value) -> bool {
    let record = DeclaredType {
        id: id.into(),
        version: version.into(),
        schema: Some(schema.as_object().unwrap().clone()),
    };
    generated::lookup("frontier")
        .unwrap()
        .declaration(&["stdin"], &[], generated::summary(record), |_| None)
        .is_some()
}

#[test]
fn private_summary_requires_matching_identity() {
    let schema: Value = serde_json::from_str(include_str!("../schemas/summary.json")).unwrap();
    assert!(accepts("slaps.summary", "1.0.0", &schema));
    assert!(!accepts("slaps.other", "1.0.0", &schema));
    assert!(!accepts("slaps.summary", "2.0.0", &schema));
}

#[test]
fn matching_identity_cannot_claim_a_reserved_writer_name() {
    let mut schema: Value = serde_json::from_str(include_str!("../schemas/summary.json")).unwrap();
    *schema.pointer_mut("/properties/_schema/const/id").unwrap() = "parley-vous.end".into();
    assert!(!accepts("parley-vous.end", "1.0.0", &schema));
}

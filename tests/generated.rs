//! The checked-in Rust binding identifies the exact CLI contract it implements.

#[test]
fn generated_binding_carries_the_declared_canon_fingerprint() {
    let ir = wesley_core::lower_schema_sdl(include_str!("../schemas/slaps.graphql")).unwrap();
    let canon = wesley_cli_lowering::lower_ir(&ir).unwrap();
    let digest = wesley_cli_canon::fingerprint_v1(&canon).unwrap();
    let binding = std::fs::read_to_string("src/generated.rs").unwrap_or_default();
    assert!(
        binding.contains(&digest),
        "src/generated.rs must carry the Wesley CLI fingerprint {digest}"
    );
}

#[test]
fn generated_binding_matches_the_pinned_parley_vous_emitter_byte_for_byte() {
    let expected = wesley_cli_rust::generate(
        include_str!("../schemas/slaps.graphql"),
        wesley_cli_rust::Target::ParleyVous,
    )
    .unwrap();
    assert_eq!(include_str!("../src/generated.rs"), expected);
}

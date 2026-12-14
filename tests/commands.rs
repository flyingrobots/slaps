//! CLI discovery and execution agree with the checked-in Wesley declaration.
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]

#[test]
fn declared_commands_describe_help() {
    let source = std::fs::read_to_string("schemas/slaps.graphql").unwrap();
    let canon =
        wesley_cli_lowering::lower_ir(&wesley_core::lower_schema_sdl(&source).unwrap()).unwrap();
    assert_eq!(canon.tool.name, "slaps");
    assert_eq!(canon.tool.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(
        canon
            .commands
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["frontier", "replay"]
    );
    let work = tempfile::tempdir().unwrap();
    for command in canon.commands {
        let help = std::process::Command::new(env!("CARGO_BIN_EXE_slaps"))
            .env_clear()
            .current_dir(work.path())
            .arg(&command.id)
            .args(["--human", "--help"])
            .output()
            .unwrap();
        assert!(help.status.success() && help.stderr.is_empty());
        assert!(
            String::from_utf8(help.stdout)
                .unwrap()
                .contains(&command.intent)
        );
    }
}

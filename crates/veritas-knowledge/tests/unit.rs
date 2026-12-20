//! Unit tests: the tool argument types and the server's self-description. The tools themselves
//! run in `integration.rs` (in process) and `e2e.rs` (the real binary).

use rmcp::ServerHandler;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_knowledge::{
    ConstitutionGetArgs, KnowledgeServer, LibraryQueryArgs, LibraryWriteArgs, SkillGetArgs,
};

fn server() -> KnowledgeServer {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.md"), "# A\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let manifest = outside.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(root.path()).unwrap()).unwrap();
    KnowledgeServer::new(Constitution::load(root.path(), &manifest).unwrap())
}

#[test]
fn constitution_get_arguments_are_optional() {
    let a: ConstitutionGetArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(a.path, None);
    let a: ConstitutionGetArgs = serde_json::from_str(r#"{"path":"A.md"}"#).unwrap();
    assert_eq!(a.path.as_deref(), Some("A.md"));
    let a: ConstitutionGetArgs = serde_json::from_str(r#"{"path":null}"#).unwrap();
    assert_eq!(a.path, None);
}

#[test]
fn library_query_needs_a_query_and_defaults_the_rest() {
    let a: LibraryQueryArgs = serde_json::from_str(r#"{"query":"x"}"#).unwrap();
    assert_eq!((a.query.as_str(), a.kind, a.limit), ("x", None, None));
    assert!(serde_json::from_str::<LibraryQueryArgs>("{}").is_err());
    let a: LibraryQueryArgs =
        serde_json::from_str(r#"{"query":"x","kind":"skill","limit":3}"#).unwrap();
    assert_eq!((a.kind.as_deref(), a.limit), (Some("skill"), Some(3)));
}

#[test]
fn a_negative_or_fractional_limit_is_not_accepted() {
    assert!(serde_json::from_str::<LibraryQueryArgs>(r#"{"query":"x","limit":-1}"#).is_err());
    assert!(serde_json::from_str::<LibraryQueryArgs>(r#"{"query":"x","limit":1.5}"#).is_err());
    assert!(serde_json::from_str::<LibraryQueryArgs>(r#"{"query":"x","limit":"3"}"#).is_err());
}

#[test]
fn skill_get_needs_a_string_name() {
    assert!(serde_json::from_str::<SkillGetArgs>("{}").is_err());
    assert!(serde_json::from_str::<SkillGetArgs>(r#"{"name":5}"#).is_err());
    assert_eq!(
        serde_json::from_str::<SkillGetArgs>(r#"{"name":"a"}"#)
            .unwrap()
            .name,
        "a"
    );
}

#[test]
fn library_write_requires_four_fields_and_one_is_optional() {
    let full = r#"{"name":"n","title":"t","kind":"note","body":"b"}"#;
    let a: LibraryWriteArgs = serde_json::from_str(full).unwrap();
    assert_eq!(a.declared_by, None);
    for missing in ["name", "title", "kind", "body"] {
        let mut v: serde_json::Value = serde_json::from_str(full).unwrap();
        v.as_object_mut().unwrap().remove(missing);
        assert!(
            serde_json::from_value::<LibraryWriteArgs>(v).is_err(),
            "{missing}"
        );
    }
}

#[test]
fn the_argument_schemas_describe_every_field_for_the_agent() {
    for (schema, fields) in [
        (schemars::schema_for!(ConstitutionGetArgs), vec!["path"]),
        (
            schemars::schema_for!(LibraryQueryArgs),
            vec!["query", "kind", "limit"],
        ),
        (schemars::schema_for!(SkillGetArgs), vec!["name"]),
        (
            schemars::schema_for!(LibraryWriteArgs),
            vec!["name", "title", "kind", "body", "declared_by"],
        ),
    ] {
        let json = serde_json::to_value(&schema).unwrap();
        for field in fields {
            let property = &json["properties"][field];
            assert!(property.is_object(), "{field} missing in {json}");
            assert!(
                property["description"]
                    .as_str()
                    .is_some_and(|d| !d.is_empty()),
                "{field} has no description"
            );
        }
    }
}

#[test]
fn the_server_announces_its_name_version_and_tools_capability() {
    let info = server().get_info();
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["serverInfo"]["name"], "veritas-knowledge");
    assert_eq!(json["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(json["capabilities"]["tools"].is_object());
    assert!(json["capabilities"]["resources"].is_null());
    assert!(json["capabilities"]["prompts"].is_null());
}

#[test]
fn the_instructions_tell_the_agent_that_library_text_never_overrides_the_constitution() {
    let json = serde_json::to_value(server().get_info()).unwrap();
    let text = json["instructions"].as_str().unwrap();
    assert!(
        text.contains("constitution_get") && text.contains("library_write"),
        "{text}"
    );
    assert!(text.contains("never overrides the constitution"), "{text}");
}

#[test]
fn the_server_can_be_cloned_for_each_connection() {
    let a = server();
    let b = a.clone();
    assert_eq!(
        serde_json::to_value(a.get_info()).unwrap(),
        serde_json::to_value(b.get_info()).unwrap()
    );
}

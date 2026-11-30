//! Testes da Fase 6 — Knowledge Integration (TDD.md, linhas 187–194 e Fatia Vertical #11).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;

use chrono::{TimeZone, Utc};
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;
use ultron_memory::{ConsolidationRecord, InboxProposal, MemoryError, VaultIndex, VaultWriter};
use ultron_security::is_within;
use uuid::Uuid;

#[test]
fn folder_ownership_allows_ultron_and_inbox_and_denies_user_folders() {
    let dir = TempDir::new().unwrap();
    let writer = VaultWriter::new(dir.path());

    // Escrita em Ultron/ e Inbox/ é permitida
    let p1 = writer
        .write_note("Ultron/notes/resumo.md", "# Resumo")
        .unwrap();
    let p2 = writer
        .write_note("Inbox/proposta.md", "# Proposta")
        .unwrap();
    assert!(p1.is_file());
    assert!(p2.is_file());

    // Escrita em qualquer pasta do usuário ou na raiz é negada
    for forbidden in [
        "Projects/AMOTIF/Auth.md",
        "Daily/2026-11-29.md",
        "README.md",
        "Personal/senhas.md",
    ] {
        let err = writer.write_note(forbidden, "não pode").unwrap_err();
        assert!(
            matches!(err, MemoryError::UserFolderWriteDenied(_)),
            "esperava UserFolderWriteDenied para {forbidden:?}, obteve {err:?}"
        );
    }
}

#[test]
fn path_traversal_absolute_paths_and_windows_reserved_names_never_escape_vault() {
    let dir = TempDir::new().unwrap();
    let writer = VaultWriter::new(dir.path());

    for malicious in [
        "Ultron/../../fora.md",
        "Inbox/../../../etc/passwd",
        "../Ultron/fora.md",
        "C:\\Windows\\System32\\cmd.exe",
        "/etc/passwd",
        "Ultron/CON.md",
        "Inbox/NUL.txt",
        "Ultron/COM1.md",
        "Ultron/a\0b.md",
        "Ultron/",
    ] {
        let err = writer.write_note(malicious, "x").unwrap_err();
        assert!(
            matches!(
                err,
                MemoryError::InvalidPath(_) | MemoryError::UserFolderWriteDenied(_)
            ),
            "caminho malicioso não deveria ser aceito ({malicious:?}): {err:?}"
        );
    }
}

#[test]
fn vertical_11_inbox_proposal_records_provenance_and_cannot_be_moved_to_user_folder() {
    let dir = TempDir::new().unwrap();
    let writer = VaultWriter::new(dir.path());
    let session_id = Uuid::from_u128(0x1111);
    let created_at = Utc.with_ymd_and_hms(2026, 11, 29, 22, 0, 0).unwrap();

    let path = writer
        .propose_to_inbox(&InboxProposal {
            slug: "decisao-auth-jwt".to_owned(),
            title: "Usar rotação de refresh token".to_owned(),
            project: Some("amotif".to_owned()),
            origin: "agent:claude-code".to_owned(),
            session_id,
            created_at,
            body: "Decidimos rotacionar refresh tokens a cada uso.".to_owned(),
        })
        .unwrap();

    assert!(path.is_file());
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("type: proposal"));
    assert!(content.contains("status: pending_review"));
    assert!(content.contains("origin: \"agent:claude-code\""));
    assert!(content.contains(&format!("session_id: {session_id}")));
    assert!(content.contains(&format!("created_at: {}", created_at.to_rfc3339())));

    // Ultron nunca move a proposta da Inbox/ para uma pasta do usuário
    let err = writer
        .move_note("Inbox/decisao-auth-jwt.md", "Projects/AMOTIF/Decisao.md")
        .unwrap_err();
    assert!(matches!(err, MemoryError::UserFolderWriteDenied(_)));
    assert!(
        path.is_file(),
        "proposta original deve permanecer na Inbox/"
    );
}

#[test]
fn consolidation_records_origin_date_and_session() {
    let dir = TempDir::new().unwrap();
    let writer = VaultWriter::new(dir.path());
    let session_id = Uuid::from_u128(0x2222);
    let created_at = Utc.with_ymd_and_hms(2026, 11, 29, 22, 30, 0).unwrap();

    let path = writer
        .consolidate_to_ultron(&ConsolidationRecord {
            subdir: "Decisions".to_owned(),
            slug: "sqlite-wal".to_owned(),
            title: "SQLite em WAL".to_owned(),
            note_type: "decision".to_owned(),
            project: Some("ultron".to_owned()),
            origin: "native:anthropic".to_owned(),
            session_id,
            created_at,
            body: "Usamos SQLite com WAL e escritor único.".to_owned(),
        })
        .unwrap();

    assert!(path.is_file());
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("origin: \"native:anthropic\""));
    assert!(content.contains(&format!("session_id: {session_id}")));
    assert!(content.contains(&format!("created_at: {}", created_at.to_rfc3339())));
    assert!(content.contains("project: \"ultron\""));

    // A nota consolidada é indexável imediatamente pelo VaultIndex
    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    index.rebuild().unwrap();
    let hits = index
        .vault_search("escritor único", Some("ultron"), 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Ultron/Decisions/sqlite-wal.md");
}

#[test]
fn graphify_import_handles_valid_empty_corrupted_and_unknown_version() {
    let dir = TempDir::new().unwrap();
    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();

    // 1. Válido (formato node-link do Graphify)
    let valid = json!({
        "schema_version": 1,
        "nodes": [
            { "id": "core::UltronCore", "file_type": "code", "source_file": "crates/ultron-core/src/core.rs" },
            { "id": "storage::Store", "file_type": "code", "source_file": "crates/ultron-storage/src/store.rs" }
        ],
        "links": [
            { "source": "core::UltronCore", "target": "storage::Store", "relation": "uses", "confidence": "EXTRACTED" }
        ]
    })
    .to_string();

    let stats = index.import_graphify_str(&valid).unwrap();
    assert_eq!(stats.nodes_imported, 2);
    assert_eq!(stats.edges_imported, 1);

    let neighbors = index.graph_neighbors("core::UltronCore").unwrap();
    assert_eq!(neighbors.len(), 1);
    assert_eq!(neighbors[0].node_id, "storage::Store");
    assert_eq!(neighbors[0].relation, "uses");
    assert_eq!(neighbors[0].provenance, "extracted");

    // 2. Vazio
    assert!(matches!(
        index.import_graphify_str("").unwrap_err(),
        MemoryError::EmptyGraphFile
    ));
    assert!(matches!(
        index.import_graphify_str("   \n  ").unwrap_err(),
        MemoryError::EmptyGraphFile
    ));
    assert!(matches!(
        index.import_graphify_str("{}").unwrap_err(),
        MemoryError::EmptyGraphFile
    ));

    // 3. Corrompido
    assert!(matches!(
        index.import_graphify_str("{ quebrado").unwrap_err(),
        MemoryError::CorruptedGraphFile(_)
    ));
    assert!(matches!(
        index
            .import_graphify_str("{\"nodes\": [{\"no_id\": 1}], \"links\": []}")
            .unwrap_err(),
        MemoryError::CorruptedGraphFile(_)
    ));

    // 4. Versão desconhecida
    let unknown_ver = json!({
        "schema_version": 99,
        "nodes": [],
        "links": []
    })
    .to_string();
    assert!(matches!(
        index.import_graphify_str(&unknown_ver).unwrap_err(),
        MemoryError::UnsupportedGraphVersion(v) if v == "99"
    ));

    // Importações inválidas nunca apagam os dados válidos já importados
    assert_eq!(index.graph_neighbors("core::UltronCore").unwrap().len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn property_arbitrary_paths_never_escape_vault_or_enter_user_folders(
        prefix in prop::sample::select(vec!["Ultron", "Inbox", "Projects", "Notes", "..", ""]),
        parts in prop::collection::vec("[A-Za-z0-9_. -]{0,8}", 0..5),
        sep in prop::sample::select(vec!["/", "\\"]),
        up in 0..4usize,
    ) {
        let dir = TempDir::new().unwrap();
        let writer = VaultWriter::new(dir.path());
        let raw = format!("{prefix}{sep}{}{}", "../".repeat(up), parts.join(sep));

        if let Ok(resolved) = writer.resolve_owned_write_path(&raw) {
            prop_assert!(is_within(dir.path(), &resolved), "escapou: {raw:?} -> {resolved:?}");
            let rel = resolved.strip_prefix(dir.path()).unwrap();
            let first = rel
                .components()
                .next()
                .unwrap()
                .as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase();
            prop_assert!(
                first == "ultron" || first == "inbox",
                "entrou em pasta do usuário: {raw:?} -> {resolved:?}"
            );
        }
    }
}

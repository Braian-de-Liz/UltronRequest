//! Testes da Fase 4 — Memory Engine (TDD.md, linhas 168–178).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use proptest::prelude::*;
use tempfile::TempDir;
use ultron_core::{CoreConfig, UltronCore};
use ultron_memory::{ContextSource, MemoryEngine, VaultIndex};
use ultron_testkit::{ScriptedAgent, ScriptedTurn, deterministic_ports};

fn write_note(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn incremental_create_edit_move_delete_reflects_in_fts5() {
    let dir = TempDir::new().unwrap();
    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();

    // Criar
    write_note(
        dir.path(),
        "a.md",
        "# Alpha\n\nConteúdo inicial sobre Rust.",
    );
    assert!(index.sync_file("a.md").unwrap());
    // Re-sync sem mudança não reescreve
    assert!(!index.sync_file("a.md").unwrap());
    assert_eq!(index.vault_search("Rust", None, 10).unwrap().len(), 1);

    // Editar
    write_note(dir.path(), "a.md", "# Alpha\n\nAgora fala sobre SQLite.");
    assert!(index.sync_file("a.md").unwrap());
    assert!(index.vault_search("Rust", None, 10).unwrap().is_empty());
    assert_eq!(index.vault_search("SQLite", None, 10).unwrap().len(), 1);

    // Mover
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    fs::rename(dir.path().join("a.md"), dir.path().join("sub/b.md")).unwrap();
    index.rename_file("a.md", "sub/b.md").unwrap();
    let hits = index.vault_search("SQLite", None, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "sub/b.md");

    // Apagar
    fs::remove_file(dir.path().join("sub/b.md")).unwrap();
    index.remove_file("sub/b.md").unwrap();
    assert!(index.vault_search("SQLite", None, 10).unwrap().is_empty());
}

#[test]
fn wikilinks_resolve_by_path_title_and_alias_with_backlinks_and_broken_links() {
    let dir = TempDir::new().unwrap();
    write_note(
        dir.path(),
        "Projects/AMOTIF/Auth.md",
        "---\ntitle: Autenticação\nproject: amotif\naliases: [auth-service, login]\n---\n\n# Autenticação\n\nUsa [[Fastify Plugins|plugins]] e [[Nota Inexistente]].\n",
    );
    write_note(
        dir.path(),
        "Guides/Fastify Plugins.md",
        "---\ntitle: Fastify Plugins\n---\n\n# Fastify Plugins\n\nVer também [[auth-service#Seção]].\n",
    );

    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    let stats = index.rebuild().unwrap();
    assert_eq!(stats.notes_indexed, 2);
    assert_eq!(stats.links_resolved, 2);
    assert_eq!(stats.links_broken, 1);

    let auth_links = index.vault_links("Projects/AMOTIF/Auth.md").unwrap();
    assert_eq!(auth_links.outgoing, vec!["Guides/Fastify Plugins.md"]);
    assert_eq!(auth_links.broken, vec!["Nota Inexistente"]);
    assert_eq!(auth_links.backlinks, vec!["Guides/Fastify Plugins.md"]);

    let guide_links = index.vault_links("Guides/Fastify Plugins.md").unwrap();
    assert_eq!(guide_links.outgoing, vec!["Projects/AMOTIF/Auth.md"]);
    assert!(guide_links.broken.is_empty());
    assert_eq!(guide_links.backlinks, vec!["Projects/AMOTIF/Auth.md"]);

    // Busca por alias também encontra a nota
    let by_alias = index
        .vault_search("auth-service", Some("amotif"), 5)
        .unwrap();
    assert_eq!(by_alias.len(), 1);
    assert_eq!(by_alias[0].path, "Projects/AMOTIF/Auth.md");
}

#[test]
fn natural_language_search_and_notes_by_title_still_find_the_vault() {
    let dir = TempDir::new().unwrap();
    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    write_note(
        dir.path(),
        "Projetos/AMOTIF.md",
        "# AMOTIF

Portfólio de animações.",
    );
    index.sync_file("Projetos/AMOTIF.md").unwrap();

    // Palavras que não estão todas na nota: antes não achava nada.
    let hits = index
        .vault_search("quais são meus projetos de portfólio", None, 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "Projetos/AMOTIF.md");
    assert!(
        index
            .vault_search("nada parecido xyzzy", None, 10)
            .unwrap()
            .is_empty()
    );

    // Nota citada pelo título, sem pasta nem extensão, ou sem a extensão.
    for name in ["AMOTIF", "amotif", "Projetos/AMOTIF", "Projetos/AMOTIF.md"] {
        let note = index.vault_read(name, None, 4000).unwrap();
        assert!(note.content.contains("animações"), "{name}");
    }
    assert!(index.vault_read("Inexistente", None, 4000).is_err());
}

#[test]
fn search_handles_ptbr_accents_case_and_fts5_special_characters_with_stable_order() {
    let dir = TempDir::new().unwrap();
    write_note(
        dir.path(),
        "b.md",
        "# Decisão\n\nA autenticação é obrigatória em produção.",
    );
    write_note(
        dir.path(),
        "a.md",
        "# Ação\n\nA autenticação é obrigatória em produção.",
    );

    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    index.rebuild().unwrap();

    // Sem acento e em maiúsculas encontra "autenticação" e ordena de forma estável (a.md antes de b.md no empate)
    let hits = index.vault_search("AUTENTICACAO", None, 10).unwrap();
    let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, vec!["a.md", "b.md"]);

    // Caracteres especiais do FTS5 não causam erro de sintaxe
    for tricky in [
        "autenticação*",
        "\"autenticação\" OR NOT (foo:bar)",
        "+++---***^^^",
        "NEAR/3 (autenticação)",
        "   ",
    ] {
        let _ = index.vault_search(tricky, None, 10).unwrap();
    }
}

#[test]
fn vault_outline_and_vault_read_enforce_size_limits() {
    let dir = TempDir::new().unwrap();
    write_note(
        dir.path(),
        "Decisions.md",
        "# Decisões\n\nIntrodução.\n\n## Auth\n\nUsamos tokens curtos com rotação automática.\n\n## Banco\n\nSQLite em modo WAL.\n",
    );

    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    index.rebuild().unwrap();

    let full_outline = index.vault_outline("Decisions.md", 500).unwrap();
    assert!(!full_outline.truncated);
    assert_eq!(full_outline.headings.len(), 3);
    assert_eq!(full_outline.headings[1].text, "Auth");

    let clipped_outline = index.vault_outline("Decisions.md", 20).unwrap();
    assert!(clipped_outline.truncated);
    assert!(clipped_outline.headings.len() < 3);

    // Leitura apenas da seção Auth
    let section = index.vault_read("Decisions.md", Some("Auth"), 500).unwrap();
    assert!(!section.truncated);
    assert!(section.content.contains("tokens curtos"));
    assert!(!section.content.contains("SQLite em modo WAL"));

    // Leitura com limite rígido de tamanho
    let clipped = index.vault_read("Decisions.md", Some("Auth"), 15).unwrap();
    assert!(clipped.truncated);
    assert_eq!(clipped.content.chars().count(), 15);
}

#[test]
fn external_edit_during_indexing_converges_to_final_version() {
    let dir = TempDir::new().unwrap();
    write_note(dir.path(), "nota.md", "# Versão 1\n\nConteúdo antigo.");

    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    index.rebuild().unwrap();
    assert_eq!(index.vault_search("antigo", None, 5).unwrap().len(), 1);

    // Simula edição externa concorrente com múltiplos saves seguidos
    for i in 2..=5 {
        write_note(
            dir.path(),
            "nota.md",
            &format!("# Versão {i}\n\nConteúdo revisão_{i}."),
        );
        index.sync_file("nota.md").unwrap();
    }

    assert!(index.vault_search("antigo", None, 5).unwrap().is_empty());
    assert!(index.vault_search("revisão_3", None, 5).unwrap().is_empty());
    let final_hits = index.vault_search("revisão_5", None, 5).unwrap();
    assert_eq!(final_hits.len(), 1);
    assert_eq!(final_hits[0].title, "Versão 5");
}

#[tokio::test]
async fn critical_2_inaccessible_vault_still_returns_sqlite_sessions_and_events() {
    let data_dir = TempDir::new().unwrap();
    let missing_vault = data_dir.path().join("vault-removido");
    let (ports, _clock) = deterministic_ports();
    let core = UltronCore::start(CoreConfig::new(data_dir.path()), ports)
        .await
        .unwrap();

    let agent = Arc::new(ScriptedAgent::new("claude-code"));
    agent.push_turn(ScriptedTurn::text(&["Decisão sobre autenticação salva."]));
    core.chat().register_agent(agent).await.unwrap();

    let session = core.sessions().create("sessão autenticação").await.unwrap();
    core.chat()
        .send(session.id, "claude-code", "qual o plano de autenticação?")
        .await
        .unwrap();

    let vault = VaultIndex::open_in_memory(&missing_vault).unwrap();
    let memory = MemoryEngine::new(core.store().clone(), Some(vault));

    let ctx = memory
        .retrieve_context("autenticação", None, 10)
        .await
        .unwrap();
    assert!(
        !ctx.vault_available,
        "vault ausente deve sinalizar degradação controlada"
    );
    assert_eq!(ctx.items.len(), 1);
    assert!(matches!(
        &ctx.items[0].source,
        ContextSource::Operational { session_id, .. } if *session_id == session.id
    ));
}

#[tokio::test]
async fn vertical_10_contextual_retrieval_returns_deterministic_vault_and_sqlite_items_with_provenance()
 {
    let dir = TempDir::new().unwrap();
    let vault_dir = dir.path().join("vault");
    let data_dir = dir.path().join("data");
    fs::create_dir_all(&vault_dir).unwrap();

    write_note(
        &vault_dir,
        "Projects/AMOTIF/Overview.md",
        "---\ntitle: AMOTIF Overview\nproject: amotif\n---\n\n# Overview\n\nArquitetura de autenticação JWT.\n",
    );
    write_note(
        &vault_dir,
        "Projects/AMOTIF/Decisions.md",
        "---\ntitle: Decisões\nproject: amotif\n---\n\n# Auth\n\nAutenticação com refresh token.\n",
    );

    let mut vault = VaultIndex::open_in_memory(&vault_dir).unwrap();
    vault.rebuild().unwrap();

    let (ports, _clock) = deterministic_ports();
    let core = UltronCore::start(CoreConfig::new(&data_dir), ports)
        .await
        .unwrap();
    let agent = Arc::new(ScriptedAgent::new("claude-code"));
    agent.push_turn(ScriptedTurn::text(&["Autenticação revisada."]));
    core.chat().register_agent(agent).await.unwrap();
    let session = core.sessions().create("revisão auth").await.unwrap();
    core.chat()
        .send(session.id, "claude-code", "revisar autenticação do AMOTIF")
        .await
        .unwrap();

    let memory = MemoryEngine::new(core.store().clone(), Some(vault));
    let first = memory
        .retrieve_context("autenticação", Some("amotif"), 10)
        .await
        .unwrap();
    let second = memory
        .retrieve_context("autenticação", Some("amotif"), 10)
        .await
        .unwrap();

    // Ordem e conjunto 100% determinísticos
    assert_eq!(first, second);
    assert!(first.vault_available);

    let has_vault = first
        .items
        .iter()
        .any(|i| matches!(i.source, ContextSource::Vault { .. }));
    let has_sqlite = first
        .items
        .iter()
        .any(|i| matches!(i.source, ContextSource::Operational { .. }));
    assert!(has_vault, "deve incluir trechos do vault com origem");
    assert!(has_sqlite, "deve incluir trechos do SQLite com origem");
}

#[test]
fn indexing_and_querying_performance_within_budget() {
    let dir = TempDir::new().unwrap();
    for i in 0..500 {
        write_note(
            dir.path(),
            &format!("notes/n_{i:04}.md"),
            &format!(
                "---\ntitle: Nota {i}\nproject: perf\n---\n\n# Seção {i}\n\nTexto da nota {i} com termo chave_{} e link [[Nota {}]].\n",
                i % 25,
                (i + 1) % 500
            ),
        );
    }

    let start = Instant::now();
    let mut index = VaultIndex::open_in_memory(dir.path()).unwrap();
    let stats = index.rebuild().unwrap();
    let index_elapsed = start.elapsed();

    assert_eq!(stats.notes_indexed, 500);
    assert_eq!(stats.links_resolved, 500);
    assert!(
        index_elapsed.as_secs() < 5,
        "indexação de 500 notas excedeu o orçamento: {index_elapsed:?}"
    );

    let q_start = Instant::now();
    let hits = index.vault_search("chave_7", Some("perf"), 20).unwrap();
    let query_elapsed = q_start.elapsed();
    assert_eq!(hits.len(), 20);
    assert!(
        query_elapsed.as_millis() < 250,
        "consulta FTS5 excedeu o orçamento: {query_elapsed:?}"
    );
}

#[derive(Debug, Clone)]
enum VaultOp {
    Write {
        idx: usize,
        body_id: u8,
        link_to: usize,
    },
    Delete {
        idx: usize,
    },
}

fn op_strategy() -> impl Strategy<Value = VaultOp> {
    prop_oneof![
        (0..6usize, 0..10u8, 0..7usize).prop_map(|(idx, body_id, link_to)| VaultOp::Write {
            idx,
            body_id,
            link_to
        }),
        (0..6usize).prop_map(|idx| VaultOp::Delete { idx }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn property_incremental_indexing_matches_full_rebuild(
        ops in prop::collection::vec(op_strategy(), 1..20)
    ) {
        let dir = TempDir::new().unwrap();
        let mut incremental = VaultIndex::open_in_memory(dir.path()).unwrap();

        for op in ops {
            match op {
                VaultOp::Write { idx, body_id, link_to } => {
                    let rel = format!("n{idx}.md");
                    let content = format!(
                        "---\ntitle: Nota {idx}\naliases: [a{idx}]\n---\n\n# Nota {idx}\n\nCorpo {body_id} aponta para [[Nota {link_to}]].\n"
                    );
                    write_note(dir.path(), &rel, &content);
                    incremental.sync_file(&rel).unwrap();
                }
                VaultOp::Delete { idx } => {
                    let rel = format!("n{idx}.md");
                    let full = dir.path().join(&rel);
                    if full.exists() {
                        fs::remove_file(full).unwrap();
                    }
                    incremental.remove_file(&rel).unwrap();
                }
            }
        }

        let mut fresh = VaultIndex::open_in_memory(dir.path()).unwrap();
        fresh.rebuild().unwrap();

        prop_assert_eq!(
            incremental.snapshot_state().unwrap(),
            fresh.snapshot_state().unwrap()
        );
    }
}

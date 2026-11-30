//! CLI-Anything: descoberta dos `cli-anything-*`, execução sem shell e
//! política (rodar comando sempre pede aprovação, em qualquer perfil).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};
use ultron_app::cli_anything::{self, Harness};
use ultron_app::tools::{AppTools, CLI_HELP, CLI_LIST, CLI_RUN, default_tool_rules};
use ultron_core::{ToolExecution, ToolOutput, ToolRuntime};
use ultron_security::{
    AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest, ToolCall,
};
use ultron_testkit::RecordingAudit;
use uuid::Uuid;

/// CLI falso: imprime cada argumento numa linha, entre colchetes. Assim dá
/// para ver exatamente o que chegou, sem interpretação de shell.
const ECHO_ARGS: &str = "#!/bin/sh\nfor a in \"$@\"; do printf '[%s]\\n' \"$a\"; done\n";

fn script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

async fn call(tools: &AppTools, tool: &str, input: Value) -> ToolOutput {
    tools
        .run(ToolExecution {
            correlation_id: Uuid::new_v4(),
            call_id: String::from("c1"),
            call_hash: String::from("h"),
            tool: tool.to_owned(),
            input,
        })
        .await
}

#[test]
fn descobre_so_executaveis_com_o_prefixo_e_o_primeiro_do_path_vence() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    script(a.path(), "cli-anything-gimp", ECHO_ARGS);
    script(b.path(), "cli-anything-gimp", ECHO_ARGS); // sombra: ignorado
    script(b.path(), "cli-anything-blender", ECHO_ARGS);
    script(b.path(), "gimp", ECHO_ARGS); // sem prefixo
    // Com prefixo mas sem permissão de execução.
    std::fs::write(b.path().join("cli-anything-inkscape"), ECHO_ARGS).unwrap();

    let path = std::env::join_paths([a.path(), b.path(), Path::new("/nao/existe")]).unwrap();
    let found = cli_anything::discover(&path);
    let names: Vec<_> = found.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["blender", "gimp"]);
    let gimp = found.iter().find(|h| h.name == "gimp").unwrap();
    assert!(gimp.path.starts_with(a.path()));
}

#[tokio::test]
async fn roda_sem_shell_com_json_primeiro_e_na_pasta_do_projeto() {
    let bin = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = script(bin.path(), "cli-anything-gimp", ECHO_ARGS);
    let pwd = script(bin.path(), "cli-anything-pwd", "#!/bin/sh\npwd\n");
    let tools = AppTools::new(root.path()).with_cli_harnesses(vec![
        Harness {
            name: "gimp".into(),
            path,
        },
        Harness {
            name: "pwd".into(),
            path: pwd,
        },
    ]);

    let out = call(
        &tools,
        CLI_RUN,
        json!({ "program": "gimp", "args": ["layer", "add", "-n", "Fundo; rm -rf ~", "$(whoami)"] }),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        out.content,
        "[--json]\n[layer]\n[add]\n[-n]\n[Fundo; rm -rf ~]\n[$(whoami)]"
    );

    let plain = call(
        &tools,
        CLI_RUN,
        json!({ "program": "gimp", "args": ["info"], "json": false }),
    )
    .await;
    assert_eq!(plain.content, "[info]");

    let cwd = call(&tools, CLI_RUN, json!({ "program": "pwd", "args": ["x"] })).await;
    let expected = std::fs::canonicalize(root.path()).unwrap();
    assert_eq!(std::fs::canonicalize(cwd.content.trim()).unwrap(), expected);
}

#[tokio::test]
async fn ajuda_lista_e_recusas() {
    let bin = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = script(bin.path(), "cli-anything-gimp", ECHO_ARGS);
    let tools = AppTools::new(root.path()).with_cli_harnesses(vec![Harness {
        name: "gimp".into(),
        path,
    }]);

    let list = call(&tools, CLI_LIST, json!({})).await;
    assert_eq!(list.content, "gimp (cli-anything-gimp)");

    let help = call(
        &tools,
        CLI_HELP,
        json!({ "program": "gimp", "command": ["layer"] }),
    )
    .await;
    assert_eq!(help.content, "[layer]\n[--help]");

    // Programa que não foi descoberto: nem tenta rodar.
    let unknown = call(
        &tools,
        CLI_RUN,
        json!({ "program": "bash", "args": ["-c", "id"] }),
    )
    .await;
    assert!(unknown.is_error);
    assert!(
        unknown.content.contains("não instalado"),
        "{}",
        unknown.content
    );

    // Sem argumentos cairia no modo interativo, que travaria o turno.
    let empty = call(&tools, CLI_RUN, json!({ "program": "gimp", "args": [] })).await;
    assert!(empty.is_error);

    // Item que não é texto não é descartado em silêncio.
    let bad = call(
        &tools,
        CLI_RUN,
        json!({ "program": "gimp", "args": ["a", 1] }),
    )
    .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn codigo_de_saida_e_stderr_chegam_ao_modelo() {
    let bin = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = script(
        bin.path(),
        "cli-anything-fail",
        "#!/bin/sh\necho parcial\necho 'camada inexistente' >&2\nexit 3\n",
    );
    let tools = AppTools::new(root.path()).with_cli_harnesses(vec![Harness {
        name: "fail".into(),
        path,
    }]);
    let out = call(&tools, CLI_RUN, json!({ "program": "fail", "args": ["x"] })).await;
    assert!(out.is_error);
    assert!(out.content.contains("código 3"), "{}", out.content);
    assert!(out.content.contains("parcial"));
    assert!(out.content.contains("[stderr]\ncamada inexistente"));
}

#[test]
fn tempo_limite_encerra_o_processo() {
    let bin = tempfile::tempdir().unwrap();
    let path = script(
        bin.path(),
        "cli-anything-slow",
        "#!/bin/sh\necho comecou\nexec sleep 30\n",
    );
    let started = std::time::Instant::now();
    let err = cli_anything::run(
        &path,
        &[String::from("x")],
        bin.path(),
        std::time::Duration::from_millis(300),
    )
    .unwrap_err();
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert!(err.contains("tempo limite"), "{err}");
    assert!(err.contains("comecou"), "{err}");
}

#[test]
fn tempo_limite_mata_tambem_os_processos_filhos() {
    let bin = tempfile::tempdir().unwrap();
    let marker = bin.path().join("filho-vivo");
    // O CLI abre um "programa" filho (sem exec) que seguraria o pipe aberto
    // e, se sobrevivesse, criaria o arquivo depois de 1,5 s.
    let body = format!(
        "#!/bin/sh\n(sleep 1.5; touch '{}') &\nsleep 30\n",
        marker.display()
    );
    let path = script(bin.path(), "cli-anything-tree", &body);
    let started = std::time::Instant::now();
    let err = cli_anything::run(
        &path,
        &[String::from("x")],
        bin.path(),
        std::time::Duration::from_millis(300),
    )
    .unwrap_err();
    assert!(err.contains("tempo limite"), "{err}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    std::thread::sleep(std::time::Duration::from_millis(2000));
    assert!(
        !marker.exists(),
        "processo filho sobreviveu ao tempo limite"
    );
}

#[tokio::test]
async fn sem_cli_instalado_nenhuma_ferramenta_aparece() {
    let root = tempfile::tempdir().unwrap();
    let tools = AppTools::new(root.path());
    let names: Vec<String> = tools.definitions().into_iter().map(|d| d.name).collect();
    assert!(!names.iter().any(|n| n.starts_with("cli_")), "{names:?}");

    let bin = tempfile::tempdir().unwrap();
    let path = script(bin.path(), "cli-anything-gimp", ECHO_ARGS);
    let tools = tools.with_cli_harnesses(vec![Harness {
        name: "gimp".into(),
        path,
    }]);
    let defs = tools.definitions();
    let run = defs.iter().find(|d| d.name == CLI_RUN).unwrap();
    assert_eq!(
        run.input_schema["properties"]["program"]["enum"],
        json!(["gimp"])
    );
    assert!(defs.iter().any(|d| d.name == CLI_HELP));
    assert!(defs.iter().any(|d| d.name == CLI_LIST));
}

fn decide(profile: AutonomyProfile, tool: &str) -> PolicyDecision {
    let mut engine = PolicyEngine::new(
        PolicyConfig {
            profile,
            rules: default_tool_rules(),
        },
        RecordingAudit::new(),
    );
    let request = PolicyRequest::parse(ToolCall {
        session_id: Uuid::new_v4(),
        provider_id: String::from("native"),
        project: String::from("p"),
        tool: tool.to_owned(),
        input: json!({ "program": "gimp", "args": ["layer", "add"] }),
        root: std::env::temp_dir(),
    })
    .unwrap();
    engine.decide(&request, chrono::Utc::now())
}

#[test]
fn rodar_comando_pede_aprovacao_ate_no_sandbox_autonomo() {
    for profile in [
        AutonomyProfile::Assisted,
        AutonomyProfile::AutonomousSandbox,
    ] {
        assert!(
            matches!(
                decide(profile, CLI_RUN),
                PolicyDecision::RequireApproval { .. }
            ),
            "{profile:?}"
        );
        assert!(matches!(
            decide(profile, CLI_HELP),
            PolicyDecision::Allow { .. }
        ));
        assert!(matches!(
            decide(profile, CLI_LIST),
            PolicyDecision::Allow { .. }
        ));
    }
    // Observer só consulta: listar sim, rodar programa (nem a ajuda) não.
    assert!(matches!(
        decide(AutonomyProfile::Observer, CLI_LIST),
        PolicyDecision::Allow { .. }
    ));
    assert!(matches!(
        decide(AutonomyProfile::Observer, CLI_HELP),
        PolicyDecision::Deny { .. }
    ));
    assert!(matches!(
        decide(AutonomyProfile::Observer, CLI_RUN),
        PolicyDecision::Deny { .. }
    ));
}

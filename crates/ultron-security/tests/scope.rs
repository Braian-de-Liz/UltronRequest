//! Escopo de arquivos com várias pastas e pastas protegidas.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use serde_json::json;
use ultron_security::{
    FileScope, PathError, PolicyRequest, RequestError, ScopeHandle, ToolCall, normalize_in,
    strip_verbatim,
};
use uuid::Uuid;

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    extra: PathBuf,
    outside: PathBuf,
    scope: FileScope,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = strip_verbatim(&std::fs::canonicalize(dir.path()).unwrap());
    let home = base.join("home");
    let extra = base.join("dados");
    let outside = base.join("sistema");
    for d in [
        &home,
        &extra,
        &outside,
        &home.join(".ssh"),
        &home.join("Documentos"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(home.join(".ssh/id_ed25519"), "segredo").unwrap();
    std::fs::write(outside.join("config"), "x").unwrap();
    let scope = FileScope::new([home.clone(), extra.clone()], [home.join(".ssh")]);
    Fixture {
        _dir: dir,
        home,
        extra,
        outside,
        scope,
    }
}

#[test]
fn qualquer_pasta_do_escopo_vale_e_relativos_partem_da_pasta_de_trabalho() {
    let f = fixture();
    let work = f.home.join("Documentos");
    assert_eq!(
        normalize_in(&work, &f.scope, "nota.md").unwrap(),
        work.join("nota.md")
    );
    // Sair da pasta de trabalho para outra pasta liberada é permitido.
    assert_eq!(
        normalize_in(&work, &f.scope, "../../dados/planilha.csv").unwrap(),
        f.extra.join("planilha.csv")
    );
    let absolute = f.extra.join("a.txt");
    assert_eq!(
        normalize_in(&work, &f.scope, &absolute.to_string_lossy()).unwrap(),
        absolute
    );
}

#[test]
fn fora_do_escopo_e_pastas_protegidas_sao_recusadas() {
    let f = fixture();
    let raw = f.outside.join("config");
    assert_eq!(
        normalize_in(&f.home, &f.scope, &raw.to_string_lossy()),
        Err(PathError::OutsideRoot)
    );
    assert_eq!(
        normalize_in(&f.home, &f.scope, ".ssh/id_ed25519"),
        Err(PathError::Blocked)
    );
    assert_eq!(
        normalize_in(&f.home, &f.scope, "Documentos/../.ssh/nova"),
        Err(PathError::Blocked)
    );
}

#[cfg(unix)]
#[test]
fn link_simbolico_vale_pelo_destino_real() {
    let f = fixture();
    std::os::unix::fs::symlink(f.home.join(".ssh"), f.home.join("atalho")).unwrap();
    std::os::unix::fs::symlink(&f.outside, f.home.join("fora")).unwrap();
    assert_eq!(
        normalize_in(&f.home, &f.scope, "atalho/id_ed25519"),
        Err(PathError::Blocked)
    );
    assert_eq!(
        normalize_in(&f.home, &f.scope, "fora/config"),
        Err(PathError::OutsideRoot)
    );
}

#[test]
fn escopo_vazio_mantem_o_comportamento_antigo() {
    let f = fixture();
    let raw = f.extra.join("a.txt");
    assert_eq!(
        normalize_in(&f.home, &FileScope::default(), &raw.to_string_lossy()),
        Err(PathError::OutsideRoot)
    );
}

#[test]
fn pedido_da_politica_usa_o_escopo() {
    let f = fixture();
    let call = |path: PathBuf| ToolCall {
        session_id: Uuid::from_u128(1),
        provider_id: "native".to_owned(),
        project: "p".to_owned(),
        tool: "read_file".to_owned(),
        input: json!({ "path": path.to_string_lossy() }),
        root: f.home.clone(),
    };
    let ok = PolicyRequest::parse_in(call(f.extra.join("x.txt")), &f.scope).unwrap();
    assert_eq!(ok.resolved_paths(), [f.extra.join("x.txt")]);
    assert!(matches!(
        PolicyRequest::parse_in(call(f.home.join(".ssh/id_ed25519")), &f.scope),
        Err(RequestError::Path(PathError::Blocked))
    ));
    // `parse` sozinho continua restrito à pasta de trabalho.
    assert!(PolicyRequest::parse(call(f.extra.join("x.txt"))).is_err());
}

#[test]
fn handle_compartilhado_troca_o_escopo_para_todos() {
    let f = fixture();
    let handle = ScopeHandle::new(FileScope::new([f.home.clone()], []));
    let other = handle.clone();
    assert!(other.get().check(&f.extra.join("a")).is_err());
    handle.set(f.scope.clone());
    assert!(other.get().check(&f.extra.join("a")).is_ok());
}

#[test]
fn escopo_e_serializavel_para_o_hook() {
    let f = fixture();
    let text = serde_json::to_string(&f.scope).unwrap();
    let back: FileScope = serde_json::from_str(&text).unwrap();
    assert_eq!(back, f.scope);
}

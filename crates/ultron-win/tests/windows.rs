//! Testes contra o Windows real (rodam só no Windows): `cargo test -p ultron-win`.
//! Não mexem em nada na tela: só consultam e confirmam os erros.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ultron_win::{ErrorKind, format_id, parse_id};

#[test]
fn lista_processos_inclui_este() {
    let procs = ultron_win::list_processes().unwrap();
    assert!(procs.iter().any(|p| p.pid == std::process::id()));
}

#[test]
fn lista_janelas_com_ids_validos() {
    let windows = ultron_win::list_windows().unwrap();
    for w in &windows {
        assert!(!w.title.trim().is_empty());
        assert_eq!(parse_id(&w.id()), Some(w.hwnd));
        assert_eq!(format_id(w.hwnd), w.id());
    }
}

#[test]
fn menu_iniciar_tem_apps() {
    let apps = ultron_win::start_menu_apps().unwrap();
    assert!(!apps.is_empty(), "nenhum app no menu Iniciar");
    assert!(apps.iter().all(|a| !a.name.is_empty() && !a.id.is_empty()));
}

#[test]
fn janela_inexistente_da_nao_encontrado() {
    let fake = 0x7FFF_FFF0;
    assert_eq!(
        ultron_win::focus(fake).unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        ultron_win::type_text(fake, "x").unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        ultron_win::click_point(fake, 1, 1).unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        ultron_win::click_element(fake, "OK").unwrap_err().kind,
        ErrorKind::NotFound
    );
}

#[test]
fn app_inexistente_da_nao_encontrado() {
    let err = ultron_win::open_start_app("ultron-app-que-nao-existe-123").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn captura_a_tela_inteira() {
    let shot = ultron_win::capture_screen().unwrap();
    assert!(shot.width > 0 && shot.height > 0);
    assert_eq!(
        shot.bgra.len(),
        shot.width as usize * shot.height as usize * 4
    );
    // Uma tela de verdade nunca é de uma cor só.
    let first = &shot.bgra[..3];
    assert!(shot.bgra.chunks_exact(4).any(|p| &p[..3] != first));
}

#[test]
fn captura_uma_janela_aberta() {
    // Qualquer janela visível e não minimizada serve (o próprio terminal).
    let window = ultron_win::list_windows()
        .unwrap()
        .into_iter()
        .find_map(|w| ultron_win::capture_window(w.hwnd).ok());
    let shot = window.expect("nenhuma janela pôde ser capturada");
    assert_eq!(
        shot.bgra.len(),
        shot.width as usize * shot.height as usize * 4
    );
}

#[test]
fn capturar_janela_inexistente_da_nao_encontrado() {
    let err = ultron_win::capture_window(0x7FFF_FFF0).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

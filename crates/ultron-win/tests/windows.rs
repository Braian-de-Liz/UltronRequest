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

/// Janela invisível (só de mensagens) deste processo: faz o papel da janela
/// do Ultron sem aparecer na tela. Ela mora numa thread própria que processa
/// mensagens, como a thread de interface do app: assim nenhuma mensagem
/// síncrona enviada a ela (ou à janela de IME que o Windows cria junto)
/// fica esperando para sempre. A thread vive até o fim do processo de teste.
fn own_hidden_window() -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, TranslateMessage,
        WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::w;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: classe predefinida "STATIC", sem dados extras; a janela é
        // só de mensagens (pai `HWND_MESSAGE`) e invisível.
        let h = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("ultron-teste"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .unwrap();
        tx.send(h.0 as isize).unwrap();
        let mut msg = MSG::default();
        // SAFETY: laço de mensagens padrão desta thread, com um MSG local.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            // SAFETY: mensagem recém-lida por `GetMessageW`.
            let _ = unsafe { TranslateMessage(&msg) };
            // SAFETY: idem.
            unsafe { DispatchMessageW(&msg) };
        }
    });
    rx.recv().unwrap()
}

#[test]
fn janela_do_proprio_processo_e_recusada_sem_agir() {
    let own = own_hidden_window();
    let blocked = |r: ultron_win::Result<()>| r.unwrap_err().kind;
    assert_eq!(blocked(ultron_win::focus(own)), ErrorKind::Blocked);
    assert_eq!(blocked(ultron_win::type_text(own, "x")), ErrorKind::Blocked);
    assert_eq!(
        blocked(ultron_win::click_point(own, 1, 1)),
        ErrorKind::Blocked
    );
    assert_eq!(
        blocked(ultron_win::press_keys(Some(own), "enter")),
        ErrorKind::Blocked
    );
    assert_eq!(
        ultron_win::click_element(own, "OK").unwrap_err().kind,
        ErrorKind::Blocked
    );
    assert_eq!(blocked(ultron_win::close(own)), ErrorKind::Blocked);
}

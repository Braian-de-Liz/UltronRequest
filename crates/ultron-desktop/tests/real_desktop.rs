//! Desktop Operator real numa sessão gráfica (X11): acha a janela, digita
//! nela e clica num botão pelo nome acessível.
//!
//! Precisa de display, gerenciador de janelas, `xdotool`, `wmctrl`, GTK 3 e
//! AT-SPI. Por isso é `#[ignore]`; para rodar (Linux):
//!
//! ```sh
//! xvfb-run -a -s '-screen 0 1920x1080x24' dbus-run-session -- sh -c 'openbox & sleep 1; \
//!   ULTRON_ATSPI_PYTHON=python3 cargo test -p ultron-desktop --test real_desktop -- \
//!   --ignored --test-threads=1'
//! ```
//!
//! Um teste por vez: cada um abre uma janela com o mesmo título.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ultron_desktop::{NativeOsOperator, OsOperator};

#[test]
#[ignore = "precisa de sessão gráfica com xdotool, wmctrl e AT-SPI"]
fn types_into_a_real_window_and_clicks_a_button_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("salvo.txt");
    let python = std::env::var("ULTRON_ATSPI_PYTHON").unwrap_or_else(|_| "python3".into());
    let app = Command::new(&python)
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/janela_teste.py"
        ))
        .arg(&out)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    // Fecha a janela mesmo se o teste falhar (senão o display não encerra).
    struct KillOnDrop(std::process::Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _app = KillOnDrop(app);

    let os = NativeOsOperator::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    let window = loop {
        if let Some(w) = os
            .list_windows()
            .unwrap_or_default()
            .into_iter()
            .find(|w| w.title == "Ultron Teste")
        {
            break w;
        }
        assert!(Instant::now() < deadline, "a janela de teste não apareceu");
        std::thread::sleep(Duration::from_millis(200));
    };

    os.focus_window(&window.id).unwrap();
    os.type_text(&window.id, "olá do Ultron; $(rm -rf /) [x]")
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));

    // Elemento inexistente: erro claro, nada clicado.
    let missing = os.click_element(&window.id, "Excluir tudo").unwrap_err();
    assert!(missing.to_string().contains("não encontrado"), "{missing}");
    assert!(!out.exists());

    os.click_element(&window.id, "Salvar").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !out.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    // O texto chega literal: nada foi interpretado por shell.
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "olá do Ultron; $(rm -rf /) [x]"
    );
}

/// Captura real da tela e de uma janela (X11 com `import` ou `scrot`).
/// `ULTRON_CAPTURE_DUMP=<pasta>` grava as imagens para conferir.
#[test]
#[ignore = "precisa de sessão gráfica com wmctrl e import (ImageMagick) ou scrot"]
fn captures_the_screen_and_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let python = std::env::var("ULTRON_ATSPI_PYTHON").unwrap_or_else(|_| "python3".into());
    let app = Command::new(&python)
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/janela_teste.py"
        ))
        .arg(dir.path().join("x.txt"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    struct KillOnDrop(std::process::Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _app = KillOnDrop(app);

    let os = NativeOsOperator::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    let window = loop {
        if let Some(w) = os
            .list_windows()
            .unwrap_or_default()
            .into_iter()
            .find(|w| w.title == "Ultron Teste")
        {
            break w;
        }
        assert!(Instant::now() < deadline, "a janela de teste não apareceu");
        std::thread::sleep(Duration::from_millis(200));
    };
    std::thread::sleep(Duration::from_millis(500));

    let screen = os.capture_screen().unwrap();
    assert!(screen.source_width >= 640 && screen.source_height >= 480);
    assert!(screen.width <= 1568);
    assert!(screen.png.starts_with(b"\x89PNG"));

    let (info, shot) = os.capture_window("Ultron Teste").unwrap();
    assert_eq!(info.id, window.id);
    assert!(shot.source_width < screen.source_width);
    // A janela tem conteúdo (texto, botão): não é uma cor só.
    let mut reader = png::Decoder::new(std::io::Cursor::new(&shot.png))
        .read_info()
        .unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buf).unwrap();
    let first = &buf[..3];
    assert!(buf.chunks_exact(3).any(|p| p != first), "imagem uniforme");

    if std::env::var_os("ULTRON_CAPTURE_DUMP").is_some() {
        let dump = std::path::PathBuf::from(std::env::var_os("ULTRON_CAPTURE_DUMP").unwrap());
        std::fs::write(dump.join("tela.png"), &screen.png).unwrap();
        std::fs::write(dump.join("janela.png"), &shot.png).unwrap();
    }
}

//! Desktop Operator real numa sessão gráfica (X11): acha a janela, digita
//! nela e clica num botão pelo nome acessível.
//!
//! Precisa de display, gerenciador de janelas, `xdotool`, `wmctrl`, GTK 3 e
//! AT-SPI. Por isso é `#[ignore]`; para rodar (Linux):
//!
//! ```sh
//! xvfb-run -a dbus-run-session -- sh -c 'openbox & sleep 1; \
//!   ULTRON_ATSPI_PYTHON=python3 cargo test -p ultron-desktop --test real_desktop -- --ignored'
//! ```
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

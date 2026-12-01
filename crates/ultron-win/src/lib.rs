//! Chamadas nativas do Windows para o operador de sistema do Ultron.
//!
//! É o único crate do workspace com `unsafe` (FFI com a user32, UI
//! Automation e o Shell). A API pública é segura e existe em todos os
//! sistemas: fora do Windows cada função devolve [`ErrorKind::Unsupported`].
//! A lógica que não depende do sistema (escolha de elemento, plano de
//! digitação, ids de janela) fica aqui e é testada em qualquer plataforma.

use std::fmt;

#[cfg(windows)]
mod sys;
#[cfg(not(windows))]
#[path = "stub.rs"]
mod sys;

/// Janela de nível superior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    /// Nome do executável sem extensão (`notepad`), vazio se inacessível.
    pub process: String,
    pub title: String,
}

impl Window {
    /// Id estável para o agente: o HWND em hexadecimal (`0x1A2B`).
    pub fn id(&self) -> String {
        format_id(self.hwnd)
    }
}

/// Imagem capturada: pixels BGRA de cima para baixo, `width * height * 4`
/// bytes (o formato nativo do GDI; o canal alfa não é usado).
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl fmt::Debug for Capture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Processo em execução.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub name: String,
}

/// App do menu Iniciar (inclusive da Microsoft Store).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartApp {
    pub name: String,
    /// Nome de parsing dentro de `shell:AppsFolder` (AUMID ou caminho).
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Janela, elemento ou programa não encontrado.
    NotFound,
    /// O Windows impede a ação (janela de administrador, tela bloqueada).
    Blocked,
    /// A chamada ao sistema falhou.
    Failed,
    /// Não é Windows.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinError {
    pub kind: ErrorKind,
    pub message: String,
}

impl WinError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for WinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WinError {}

pub type Result<T> = std::result::Result<T, WinError>;

/// `0x1A2B`.
pub fn format_id(hwnd: isize) -> String {
    format!("0x{hwnd:X}")
}

/// `0x1A2B` (ou `1A2B`) → HWND.
pub fn parse_id(id: &str) -> Option<isize> {
    let id = id.trim();
    let hex = id
        .strip_prefix("0x")
        .or_else(|| id.strip_prefix("0X"))
        .unwrap_or(id);
    if hex.is_empty() {
        return None;
    }
    isize::from_str_radix(hex, 16).ok().filter(|h| *h != 0)
}

/// Um toque do plano de digitação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    /// Tecla virtual (Enter, Tab).
    Key(u16),
    /// Unidade UTF-16 enviada como caractere (`KEYEVENTF_UNICODE`).
    Unit(u16),
}

/// Texto → toques. Acentos, símbolos e emoji vão como caracteres Unicode
/// (nada vira atalho); quebra de linha vira Enter e tabulação vira Tab.
pub fn typing_plan(text: &str) -> Vec<Stroke> {
    const ENTER: u16 = 0x0D;
    const TAB: u16 = 0x09;
    text.replace("\r\n", "\n")
        .encode_utf16()
        .map(|unit| match unit {
            0x0A | 0x0D => Stroke::Key(ENTER),
            0x09 => Stroke::Key(TAB),
            other => Stroke::Unit(other),
        })
        .collect()
}

/// Escolhe o elemento pelo nome: igual (sem diferenciar maiúsculas) antes de
/// "contém"; elementos fora da tela só se não houver outro.
pub fn best_match<'a, I>(candidates: I, query: &str) -> Option<usize>
where
    I: IntoIterator<Item = (&'a str, bool)>,
{
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    // (rank, índice): 0 igual e visível, 1 contém e visível, 2 igual fora da
    // tela, 3 contém fora da tela.
    let mut best: Option<(u8, usize)> = None;
    for (index, (name, offscreen)) in candidates.into_iter().enumerate() {
        let name = name.trim().to_lowercase();
        let rank = if name == query {
            0
        } else if name.contains(&query) {
            1
        } else {
            continue;
        } + if offscreen { 2 } else { 0 };
        if best.is_none_or(|(r, _)| rank < r) {
            best = Some((rank, index));
            if rank == 0 {
                break;
            }
        }
    }
    best.map(|(_, index)| index)
}

/// Janelas visíveis com título, inclusive diálogos e segundas janelas.
pub fn list_windows() -> Result<Vec<Window>> {
    sys::list_windows()
}

pub fn list_processes() -> Result<Vec<Process>> {
    sys::list_processes()
}

/// Traz a janela para a frente (restaura se minimizada).
pub fn focus(hwnd: isize) -> Result<()> {
    sys::focus(hwnd)
}

/// Clique em (x, y) relativo à área interna da janela.
pub fn click_point(hwnd: isize, x: i32, y: i32) -> Result<()> {
    sys::click_point(hwnd, x, y)
}

/// Digita o texto na janela como um teclado Unicode.
pub fn type_text(hwnd: isize, text: &str) -> Result<()> {
    sys::type_text(hwnd, text)
}

/// Aciona o elemento pelo nome (UI Automation). Devolve o nome do elemento.
pub fn click_element(hwnd: isize, name: &str) -> Result<String> {
    sys::click_element(hwnd, name)
}

/// Captura a tela inteira (todos os monitores), em pixels físicos.
pub fn capture_screen() -> Result<Capture> {
    sys::capture_screen()
}

/// Captura a área interna da janela, mesmo coberta por outras. As
/// coordenadas da imagem são as mesmas de [`click_point`].
pub fn capture_window(hwnd: isize) -> Result<Capture> {
    sys::capture_window(hwnd)
}

/// Abre pelo Shell (programas registrados, atalhos, documentos,
/// `shell:AppsFolder\...`). Devolve o pid quando o Windows informa.
pub fn shell_open(target: &str, parameters: &str) -> Result<Option<u32>> {
    sys::shell_open(target, parameters)
}

/// Apps do menu Iniciar.
pub fn start_menu_apps() -> Result<Vec<StartApp>> {
    sys::start_menu_apps()
}

/// Abre o app do menu Iniciar cujo nome casa com `name`.
pub fn open_start_app(name: &str) -> Result<Option<u32>> {
    let apps = start_menu_apps()?;
    let index =
        best_match(apps.iter().map(|a| (a.name.as_str(), false)), name).ok_or_else(|| {
            WinError::new(
                ErrorKind::NotFound,
                format!("nenhum app do menu Iniciar chamado '{name}'"),
            )
        })?;
    shell_open(&format!("shell:AppsFolder\\{}", apps[index].id), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        assert_eq!(format_id(0x1A2B), "0x1A2B");
        assert_eq!(parse_id("0x1A2B"), Some(0x1A2B));
        assert_eq!(parse_id(" 0X1a2b "), Some(0x1A2B));
        assert_eq!(parse_id("1A2B"), Some(0x1A2B));
        assert_eq!(parse_id("0x"), None);
        assert_eq!(parse_id("0x0"), None);
        assert_eq!(parse_id("Bloco de Notas"), None);
    }

    #[test]
    fn typing_plan_sends_symbols_as_text() {
        use Stroke::*;
        assert_eq!(
            typing_plan("a+%{\r\nb\tç"),
            vec![
                Unit(u16::from(b'a')),
                Unit(u16::from(b'+')),
                Unit(u16::from(b'%')),
                Unit(u16::from(b'{')),
                Key(0x0D),
                Unit(u16::from(b'b')),
                Key(0x09),
                Unit(0x00E7),
            ]
        );
        // Emoji: par substituto, duas unidades.
        assert_eq!(typing_plan("😀").len(), 2);
    }

    #[test]
    fn element_choice_prefers_exact_and_visible() {
        let pick = |items: &[(&str, bool)], q: &str| best_match(items.iter().copied(), q);
        let items = [
            ("Salvar como", false),
            ("Salvar", true),
            ("salvar", false),
            ("Abrir", false),
        ];
        assert_eq!(pick(&items, "SALVAR"), Some(2));
        assert_eq!(pick(&items[..2], "salvar"), Some(0)); // visível contém > fora da tela igual
        assert_eq!(pick(&items, "abr"), Some(3));
        assert_eq!(pick(&items, "fechar"), None);
        assert_eq!(pick(&items, "  "), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_get_a_clear_error() {
        let err = list_windows().unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unsupported);
        assert_eq!(focus(1).unwrap_err().kind, ErrorKind::Unsupported);
    }
}

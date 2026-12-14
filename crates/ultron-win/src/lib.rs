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

/// Estado em que uma janela fica ao ser reposicionada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowState {
    Maximize,
    Minimize,
    Restore,
}

/// Novo estado e/ou posição e tamanho (pixels de tela) de uma janela. O que
/// vier vazio fica como está.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Placement {
    pub state: Option<ShowState>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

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

/// Quem é dono de uma janela: usado para decidir se digitar ou teclar nela
/// pede aprovação (terminal, programa como administrador, app sensível).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowOwner {
    pub hwnd: isize,
    pub pid: u32,
    /// Nome do executável sem extensão, vazio se inacessível.
    pub process: String,
    pub title: String,
    /// Classe da janela (`#32770` para caixas de diálogo como Executar).
    pub class: String,
    /// Roda como administrador, ou não deu para saber (falha fechada).
    pub elevated: bool,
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

/// Uma combinação de teclas: modificadores (pressionados nessa ordem) e a
/// tecla principal, como códigos de tecla virtual do Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub modifiers: Vec<u16>,
    pub key: u16,
}

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_ALT: u16 = 0x12;
const VK_LWIN: u16 = 0x5B;

fn modifier_vk(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" | "ctl" => VK_CONTROL,
        "shift" => VK_SHIFT,
        "alt" | "option" => VK_ALT,
        "win" | "windows" | "super" | "meta" | "cmd" => VK_LWIN,
        _ => return None,
    })
}

/// Tecla pelo nome (`enter`, `f5`, `a`, `pagedown`...) → tecla virtual.
pub fn key_vk(name: &str) -> Option<u16> {
    let name = name.trim().to_lowercase();
    if let Some(vk) = modifier_vk(&name) {
        return Some(vk);
    }
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u16);
        }
        if c.is_ascii_digit() {
            return Some(c as u16);
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    Some(match name.as_str() {
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" | "spacebar" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "printscreen" | "prtsc" => 0x2C,
        "capslock" => 0x14,
        "menu" | "apps" | "contextmenu" => 0x5D,
        "volumemute" | "mute" => 0xAD,
        "volumedown" => 0xAE,
        "volumeup" => 0xAF,
        "nexttrack" => 0xB0,
        "prevtrack" | "previoustrack" => 0xB1,
        "stop" | "mediastop" => 0xB2,
        "playpause" | "play" | "pause" => 0xB3,
        _ => return None,
    })
}

/// Teclas que o Windows marca como estendidas (setas, Home, Delete...).
pub fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5D)
}

/// `"ctrl+shift+esc"`, `"alt+f4"`, `"ctrl+a delete"` → combinações em
/// sequência (separadas por espaço ou vírgula; `+` junta numa só).
pub fn parse_keys(spec: &str) -> Result<Vec<Chord>> {
    let bad = |why: String| WinError::new(ErrorKind::NotFound, why);
    let mut chords = Vec::new();
    for combo in spec
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|c| !c.is_empty())
    {
        let parts: Vec<String> = combo.split('+').map(|p| p.trim().to_lowercase()).collect();
        if parts.iter().any(String::is_empty) {
            return Err(bad(format!("combinação inválida: {combo}")));
        }
        let (last, mods) = parts
            .split_last()
            .ok_or_else(|| bad(String::from("vazio")))?;
        let mut modifiers = Vec::new();
        for m in mods {
            let vk = modifier_vk(m).ok_or_else(|| {
                bad(format!(
                    "'{m}' não é modificador (ctrl, shift, alt, win) em {combo}"
                ))
            })?;
            if !modifiers.contains(&vk) {
                modifiers.push(vk);
            }
        }
        let key = key_vk(last).ok_or_else(|| bad(format!("tecla desconhecida: {last}")))?;
        chords.push(Chord { modifiers, key });
    }
    if chords.is_empty() {
        return Err(bad(String::from("nenhuma tecla informada")));
    }
    if chords.len() > 32 {
        return Err(bad(String::from("no máximo 32 combinações por vez")));
    }
    Ok(chords)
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

/// Dono da janela indicada, ou da que está em primeiro plano (`None`).
pub fn window_owner(hwnd: Option<isize>) -> Result<WindowOwner> {
    sys::window_owner(hwnd)
}

/// Traz a janela para a frente (restaura se minimizada). Recusa as janelas
/// do próprio Ultron.
pub fn focus(hwnd: isize) -> Result<()> {
    sys::focus(hwnd)
}

/// Foca a janela e depois a maximiza, minimiza, restaura ou move e
/// redimensiona. Devolve `(x, y, largura, altura)` finais. Recusa as janelas
/// do próprio Ultron.
pub fn place(hwnd: isize, placement: Placement) -> Result<(i32, i32, i32, i32)> {
    sys::place(hwnd, placement)
}

/// Pede à janela que feche, como o X da barra de título.
pub fn close(hwnd: isize) -> Result<()> {
    sys::close(hwnd)
}

/// Clique em (x, y) relativo à área interna da janela. Só clica se o ponto
/// cair nela (ou numa janela do mesmo programa, como um menu aberto); se
/// outra janela cobre o ponto, devolve [`ErrorKind::Blocked`] sem clicar.
/// Recusa as janelas do próprio Ultron.
pub fn click_point(hwnd: isize, x: i32, y: i32) -> Result<()> {
    sys::click_point(hwnd, x, y)
}

/// Digita o texto na janela como um teclado Unicode. Recusa as janelas do
/// próprio Ultron.
pub fn type_text(hwnd: isize, text: &str) -> Result<()> {
    sys::type_text(hwnd, text)
}

/// Pressiona combinações de teclas (`parse_keys`), com a janela em foco
/// antes quando `hwnd` é informado. Recusa as janelas do próprio Ultron,
/// inclusive quando, sem `hwnd`, ele é a janela da frente.
pub fn press_keys(hwnd: Option<isize>, spec: &str) -> Result<()> {
    let chords = parse_keys(spec)?;
    sys::press_keys(hwnd, chords)
}

/// Aciona o elemento pelo nome (UI Automation). Devolve o nome do elemento.
/// Recusa as janelas do próprio Ultron.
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

/// Volume do alto-falante padrão: nível de 0,0 a 1,0 e se está mudo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

/// Lê e, se pedido, muda o volume do dispositivo de saída padrão. Devolve o
/// estado depois da mudança.
pub fn set_volume(level: Option<f32>, muted: Option<bool>) -> Result<Volume> {
    if let Some(level) = level
        && !(0.0..=1.0).contains(&level)
    {
        return Err(WinError::new(
            ErrorKind::Failed,
            "volume deve ficar entre 0 e 100",
        ));
    }
    sys::set_volume(level, muted)
}

/// Bloqueia a sessão (como Win+L).
pub fn lock_workstation() -> Result<()> {
    sys::lock_workstation()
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

    #[test]
    fn key_specs_become_virtual_keys() {
        let chords = super::parse_keys("ctrl+shift+esc").unwrap();
        assert_eq!(chords.len(), 1);
        assert_eq!(chords[0].modifiers, vec![0x11, 0x10]);
        assert_eq!(chords[0].key, 0x1B);

        let seq = super::parse_keys("Ctrl+A, delete  enter").unwrap();
        assert_eq!(
            seq.iter().map(|c| c.key).collect::<Vec<_>>(),
            vec![0x41, 0x2E, 0x0D]
        );
        assert_eq!(super::parse_keys("alt+f4").unwrap()[0].key, 0x73);
        assert_eq!(super::parse_keys("win+r").unwrap()[0].modifiers, vec![0x5B]);
        assert_eq!(super::parse_keys("win").unwrap()[0].key, 0x5B);
        assert!(super::is_extended(0x2E) && !super::is_extended(0x41));

        assert!(super::parse_keys("").is_err());
        assert!(super::parse_keys("ctrl+").is_err());
        assert!(super::parse_keys("a+b").is_err()); // 'a' não é modificador
        assert!(super::parse_keys("ctrl+banana").is_err());
    }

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

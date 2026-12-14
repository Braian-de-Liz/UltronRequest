//! Implementação Windows. Todo `unsafe` do projeto mora aqui.
//!
//! Regras seguidas em todo o módulo:
//! - HWNDs vêm do próprio Windows (`EnumWindows`) ou do agente; um HWND
//!   inválido não causa comportamento indefinido, só faz a API falhar.
//! - Buffers passados ao sistema são fatias Rust com o tamanho certo.
//! - Handles são fechados por [`OwnedHandle`]; strings alocadas pelo COM são
//!   liberadas com `CoTaskMemFree` logo depois de copiadas.
//! - Cada operação roda numa thread própria, com DPI por monitor (as
//!   coordenadas são pixels físicos) e, quando usa COM, o COM inicializado e
//!   finalizado nela mesma. Nada de COM cruza threads.

use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen,
    CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetDIBits, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetProcessId,
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, ExpandCollapseState_Expanded, IUIAutomation, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, TreeScope_Descendants,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_NamePropertyId,
    UIA_SelectionItemPatternId, UIA_TogglePatternId,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_MENU,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GA_ROOT, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetClientRect,
    GetForegroundWindow, GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, PW_RENDERFULLCONTENT, PostMessageW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWNORMAL, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetCursorPos, SetForegroundWindow, SetWindowPos, ShowWindow, WM_CLOSE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WindowFromPoint,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Shutdown::LockWorkStation;

use crate::{
    Capture, Chord, ErrorKind, Process, Result, StartApp, Stroke, Volume, WinError, Window,
    WindowOwner, best_match,
};

/// Quanto esperar a busca de um elemento (árvores grandes, como navegadores).
const FIND_TIMEOUT: Duration = Duration::from_secs(45);
/// Quanto esperar o `Invoke`: se um diálogo modal abrir, ele só volta quando
/// o diálogo fechar — o clique já aconteceu.
const INVOKE_TIMEOUT: Duration = Duration::from_secs(5);

fn failed(context: &str, e: impl std::fmt::Display) -> WinError {
    WinError::new(ErrorKind::Failed, format!("{context}: {e}"))
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

// ---------------------------------------------------------------------------
// Infraestrutura: threads, COM, handles.

/// Roda `work` numa thread nova, com DPI por monitor (e COM, se pedido).
fn on_thread<T, F>(com: Option<COINIT>, work: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    std::thread::spawn(move || {
        // SAFETY: só muda o modo de DPI desta thread recém-criada.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let _com = match com {
            Some(mode) => Some(Com::init(mode)?),
            None => None,
        };
        work()
    })
    .join()
    .unwrap_or_else(|_| Err(WinError::new(ErrorKind::Failed, "a operação nativa falhou")))
}

/// COM inicializado nesta thread enquanto o valor viver.
struct Com;

impl Com {
    fn init(mode: COINIT) -> Result<Self> {
        // SAFETY: inicializa o COM da thread atual; o par `CoUninitialize`
        // roda no `Drop`, na mesma thread (o tipo não sai dela).
        let hr = unsafe { CoInitializeEx(None, mode) };
        hr.ok().map_err(|e| failed("COM", e))?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: pareado com o `CoInitializeEx` bem-sucedido em `init`.
        unsafe { CoUninitialize() }
    }
}

/// Handle do kernel fechado ao sair de escopo.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: o handle foi aberto por nós e é fechado uma única vez.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Copia e libera uma string alocada pelo COM.
fn take_com_string(text: PWSTR) -> String {
    // SAFETY: `text` veio de uma API que devolve string terminada em zero
    // alocada com `CoTaskMemAlloc`; é lida uma vez e liberada em seguida.
    let copy = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: ver acima; ninguém mais usa o ponteiro.
    unsafe { CoTaskMemFree(Some(text.0 as *const c_void)) };
    copy
}

// ---------------------------------------------------------------------------
// Janelas e processos.

pub fn list_windows() -> Result<Vec<Window>> {
    on_thread(None, || {
        let mut handles: Vec<isize> = Vec::new();
        // SAFETY: o callback só roda durante `EnumWindows` e recebe, via
        // LPARAM, um ponteiro para `handles`, que vive até o fim da chamada.
        unsafe {
            EnumWindows(
                Some(collect_window),
                LPARAM(&mut handles as *mut Vec<isize> as isize),
            )
        }
        .map_err(|e| failed("EnumWindows", e))?;
        Ok(handles.into_iter().filter_map(describe_window).collect())
    })
}

unsafe extern "system" fn collect_window(h: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` é o `&mut Vec<isize>` passado por `list_windows`,
    // vivo e sem outro acesso enquanto `EnumWindows` roda.
    let handles = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
    handles.push(h.0 as isize);
    BOOL::from(true)
}

/// Só janelas que uma pessoa veria: visíveis, com título, que não são de
/// ferramenta nem "escondidas" pelo DWM (apps da Store suspensos).
fn describe_window(raw: isize) -> Option<Window> {
    let h = hwnd(raw);
    // SAFETY: consultas só de leitura; HWND inválido apenas devolve falso/0.
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return None;
    }
    // SAFETY: idem.
    let ex_style = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
        return None;
    }
    let mut cloaked: u32 = 0;
    // SAFETY: o buffer é um u32 local e o tamanho informado é o dele.
    let cloak = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloak.is_ok() && cloaked != 0 {
        return None;
    }
    let title = window_title(h);
    if title.trim().is_empty() {
        return None;
    }
    let pid = window_pid(h);
    Some(Window {
        hwnd: raw,
        pid,
        process: process_name(pid).unwrap_or_default(),
        title,
    })
}

fn window_title(h: HWND) -> String {
    // SAFETY: leitura do tamanho do título.
    let len = unsafe { GetWindowTextLengthW(h) };
    if len <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; len as usize + 1];
    // SAFETY: o buffer tem `len + 1` posições e a API recebe esse tamanho.
    let copied = unsafe { GetWindowTextW(h, &mut buffer) };
    String::from_utf16_lossy(&buffer[..copied.max(0) as usize]).replace(['\t', '\r', '\n'], " ")
}

fn window_class(h: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: o buffer local tem 256 posições e a API recebe esse tamanho.
    let copied = unsafe { GetClassNameW(h, &mut buffer) };
    String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
}

pub fn window_owner(target: Option<isize>) -> Result<WindowOwner> {
    on_thread(None, move || {
        let h = match target {
            Some(raw) => hwnd(raw),
            None => {
                let h = foreground();
                if h.0.is_null() {
                    return Err(WinError::new(
                        ErrorKind::NotFound,
                        "nenhuma janela em primeiro plano",
                    ));
                }
                // A janela de nível superior, não um controle filho.
                // SAFETY: consulta só de leitura.
                let root = unsafe { GetAncestor(h, GA_ROOT) };
                if root.0.is_null() { h } else { root }
            }
        };
        ensure_window(h)?;
        let pid = window_pid(h);
        // Sem acesso ao processo: falha fechada, conta como elevado.
        let elevated = match open_process(pid) {
            Some(process) => elevated(process.0),
            None => true,
        };
        Ok(WindowOwner {
            hwnd: h.0 as isize,
            pid,
            process: process_name(pid).unwrap_or_default(),
            title: window_title(h),
            class: window_class(h),
            elevated,
        })
    })
}

fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` é um u32 local válido para escrita.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// A janela é do próprio processo (o Ultron)?
fn is_own(h: HWND) -> bool {
    // SAFETY: consulta o id do próprio processo.
    window_pid(h) == unsafe { GetCurrentProcessId() }
}

/// Recusa agir numa janela do próprio Ultron: um clique ou uma tecla nela
/// aprovaria, cancelaria ou digitaria no próprio chat.
fn ensure_not_self(h: HWND) -> Result<()> {
    if is_own(h) {
        return Err(WinError::new(
            ErrorKind::Blocked,
            "essa janela é do próprio Ultron; ele não clica, digita nem tecla nela",
        ));
    }
    Ok(())
}

/// Janelas de nível superior visíveis do próprio processo.
fn own_windows() -> Vec<isize> {
    let mut handles: Vec<isize> = Vec::new();
    // SAFETY: ver `list_windows`: o callback só roda durante a chamada e
    // recebe um ponteiro para `handles`, vivo até o fim dela.
    let _ = unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM(&mut handles as *mut Vec<isize> as isize),
        )
    };
    handles
        .into_iter()
        .filter(|&raw| {
            let h = hwnd(raw);
            // SAFETY: consulta só de leitura.
            unsafe { IsWindowVisible(h) }.as_bool() && is_own(h)
        })
        .collect()
}

/// Enquanto vive, as janelas do Ultron que estavam "sempre no topo" (modo
/// flutuante) descem para o fundo, para não engolir o clique dado em outra
/// janela. No `Drop` voltam para o topo, sem roubar o foco.
struct OwnTopmostLowered(Vec<isize>);

impl OwnTopmostLowered {
    fn lower() -> Self {
        let is_topmost = |raw: isize| {
            // SAFETY: consulta só de leitura.
            let ex_style = unsafe { GetWindowLongW(hwnd(raw), GWL_EXSTYLE) } as u32;
            ex_style & WS_EX_TOPMOST.0 != 0
        };
        let lowered: Vec<isize> = own_windows()
            .into_iter()
            .filter(|&r| is_topmost(r))
            .collect();
        // Assíncrono: a mudança roda na thread de interface do app, e esta
        // thread nunca fica presa esperando por ela.
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        for &raw in &lowered {
            // SAFETY: muda só a ordem Z de uma janela existente do próprio
            // processo, sem mover, redimensionar nem ativar. `HWND_BOTTOM`
            // também tira o "sempre no topo".
            let _ = unsafe { SetWindowPos(hwnd(raw), Some(HWND_BOTTOM), 0, 0, 0, 0, flags) };
        }
        for _ in 0..12 {
            if !lowered.iter().any(|&r| is_topmost(r)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Self(lowered)
    }
}

impl Drop for OwnTopmostLowered {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        // O Windows entrega o clique logo depois do `SendInput`; uma folga
        // curta garante que ele já caiu na janela certa.
        std::thread::sleep(Duration::from_millis(60));
        for &raw in &self.0 {
            // SAFETY: devolve o "sempre no topo" a uma janela do próprio
            // processo, sem mover, redimensionar nem ativar. Assíncrono: esta
            // thread não espera a thread de interface do app.
            let _ = unsafe {
                SetWindowPos(
                    hwnd(raw),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                )
            };
        }
    }
}

fn open_process(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: abre só para consulta limitada; o handle vai para o guard.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(OwnedHandle)
}

fn process_name(pid: u32) -> Option<String> {
    let process = open_process(pid)?;
    let mut buffer = vec![0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: buffer de `size` unidades; a API escreve no máximo isso e
    // devolve em `size` quantas usou.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(&buffer[..size as usize]);
    std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
}

pub fn list_processes() -> Result<Vec<Process>> {
    // SAFETY: cria um snapshot dos processos; o handle vai para o guard.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map(OwnedHandle)
        .map_err(|e| failed("lista de processos", e))?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::new();
    // SAFETY: `entry` tem `dwSize` correto e é escrito pela API a cada passo.
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok();
    while more {
        let end = entry
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(entry.szExeFile.len());
        processes.push(Process {
            pid: entry.th32ProcessID,
            name: String::from_utf16_lossy(&entry.szExeFile[..end]),
        });
        // SAFETY: idem.
        more = unsafe { Process32NextW(snapshot.0, &mut entry) }.is_ok();
    }
    Ok(processes)
}

// ---------------------------------------------------------------------------
// Permissões (UIPI).

fn elevated(process: HANDLE) -> bool {
    let mut token = HANDLE::default();
    // SAFETY: `token` é uma variável local; se abrir, vai para o guard.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.is_err() {
        // Sem acesso ao token: processo protegido ou de outro nível.
        return true;
    }
    let token = OwnedHandle(token);
    let mut info = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    // SAFETY: buffer é um TOKEN_ELEVATION local com o tamanho informado.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some(&mut info as *mut TOKEN_ELEVATION as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    }
    .is_ok();
    ok && info.TokenIsElevated != 0
}

/// O Windows (UIPI) descarta teclas e cliques de um programa comum para um
/// programa elevado. Melhor dizer isso do que "clicar" sem efeito.
fn ensure_reachable(h: HWND) -> Result<()> {
    // SAFETY: pseudo-handle do próprio processo; não precisa fechar.
    if elevated(unsafe { GetCurrentProcess() }) {
        return Ok(());
    }
    let blocked = match open_process(window_pid(h)) {
        Some(process) => elevated(process.0),
        None => true,
    };
    if blocked {
        return Err(WinError::new(
            ErrorKind::Blocked,
            "a janela é de um programa rodando como administrador (ou protegido); o Windows \
             não deixa um programa comum controlá-la. Abra o Ultron como administrador ou o \
             outro programa sem elevação.",
        ));
    }
    Ok(())
}

fn ensure_window(h: HWND) -> Result<()> {
    // SAFETY: consulta só de leitura.
    if unsafe { IsWindow(Some(h)) }.as_bool() {
        Ok(())
    } else {
        Err(WinError::new(
            ErrorKind::NotFound,
            "a janela não existe mais",
        ))
    }
}

// ---------------------------------------------------------------------------
// Captura de tela (GDI).

/// Maior lado aceito: 16k pixels cobre qualquer arranjo real de monitores e
/// impede alocações absurdas se o sistema devolver tamanhos estranhos.
const MAX_CAPTURE_SIDE: i32 = 16_384;

/// DC de uma janela (ou da tela, com `None`), devolvido no `Drop`.
struct WindowDc(Option<HWND>, HDC);

impl WindowDc {
    fn get(window: Option<HWND>) -> Result<Self> {
        // SAFETY: pede o DC da janela (ou da tela); liberado no `Drop`.
        let dc = unsafe { GetDC(window) };
        if dc.is_invalid() {
            return Err(failed("captura", "GetDC"));
        }
        Ok(Self(window, dc))
    }
}

impl Drop for WindowDc {
    fn drop(&mut self) {
        // SAFETY: pareado com o `GetDC` de `get`, mesma janela e mesmo DC.
        unsafe { ReleaseDC(self.0, self.1) };
    }
}

/// DC em memória com um bitmap selecionado; tudo desfeito no `Drop`, na
/// ordem certa (devolve o objeto original, apaga o bitmap, apaga o DC).
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(reference: HDC, width: i32, height: i32) -> Result<Self> {
        // SAFETY: cria um DC em memória compatível com um DC válido.
        let dc = unsafe { CreateCompatibleDC(Some(reference)) };
        if dc.is_invalid() {
            return Err(failed("captura", "CreateCompatibleDC"));
        }
        // SAFETY: bitmap do tamanho pedido, compatível com o mesmo DC.
        let bitmap = unsafe { CreateCompatibleBitmap(reference, width, height) };
        if bitmap.is_invalid() {
            // SAFETY: o DC acabou de ser criado e não é usado depois.
            unsafe {
                let _ = DeleteDC(dc);
            }
            return Err(failed("captura", "CreateCompatibleBitmap"));
        }
        // SAFETY: seleciona o bitmap no DC; o anterior volta no `Drop`.
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            width,
            height,
        })
    }

    /// Lê os pixels como BGRA de cima para baixo.
    fn pixels(&self) -> Result<Capture> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: self.width,
                // Altura negativa: linhas de cima para baixo.
                biHeight: -self.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; self.width as usize * self.height as usize * 4];
        // SAFETY: o bitmap não pode estar selecionado num DC durante o
        // `GetDIBits`; devolve o objeto original ao DC (o `Drop` repete,
        // o que é inofensivo).
        unsafe { SelectObject(self.dc, self.previous) };
        // SAFETY: `bgra` tem exatamente largura × altura × 4 bytes, o que um
        // DIB de 32 bits com essas dimensões ocupa; `info` descreve esse
        // formato.
        let lines = unsafe {
            GetDIBits(
                self.dc,
                self.bitmap,
                0,
                self.height as u32,
                Some(bgra.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        if lines != self.height {
            return Err(failed("captura", "GetDIBits"));
        }
        Ok(Capture {
            width: self.width as u32,
            height: self.height as u32,
            bgra,
        })
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: devolve o objeto original ao DC (repetir é inofensivo).
        unsafe { SelectObject(self.dc, self.previous) };
        // SAFETY: o bitmap foi criado por nós e não está mais selecionado.
        unsafe {
            let _ = DeleteObject(self.bitmap.into());
        }
        // SAFETY: o DC foi criado por nós e é apagado uma única vez.
        unsafe {
            let _ = DeleteDC(self.dc);
        }
    }
}

fn check_size(width: i32, height: i32) -> Result<()> {
    if width <= 0 || height <= 0 {
        return Err(WinError::new(
            ErrorKind::Failed,
            "área de captura vazia (janela minimizada ou sem conteúdo)",
        ));
    }
    if width > MAX_CAPTURE_SIDE || height > MAX_CAPTURE_SIDE {
        return Err(failed(
            "captura",
            format!("tamanho inesperado {width}x{height}"),
        ));
    }
    Ok(())
}

pub fn capture_screen() -> Result<Capture> {
    on_thread(None, || {
        // SAFETY: consulta de métrica do sistema, só leitura.
        let metric = |index| unsafe { GetSystemMetrics(index) };
        let (x, y) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
        let (width, height) = (metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN));
        check_size(width, height)?;
        let screen = WindowDc::get(None)?;
        let canvas = Canvas::new(screen.1, width, height)?;
        // SAFETY: copia da tela para o bitmap em memória, ambos válidos e
        // do tamanho certo. `CAPTUREBLT` inclui janelas em camadas.
        unsafe {
            BitBlt(
                canvas.dc,
                0,
                0,
                width,
                height,
                Some(screen.1),
                x,
                y,
                SRCCOPY | CAPTUREBLT,
            )
        }
        .map_err(|e| failed("capturar a tela", e))?;
        canvas.pixels()
    })
}

pub fn capture_window(raw: isize) -> Result<Capture> {
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        // SAFETY: consulta só de leitura.
        if unsafe { IsIconic(h) }.as_bool() {
            return Err(WinError::new(
                ErrorKind::Failed,
                "a janela está minimizada; traga-a para a frente com focus_window antes",
            ));
        }
        let mut rect = RECT::default();
        // SAFETY: `rect` é local e válido para escrita.
        unsafe { GetClientRect(h, &mut rect) }.map_err(|e| failed("tamanho da janela", e))?;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        check_size(width, height)?;
        let window = WindowDc::get(Some(h))?;
        let canvas = Canvas::new(window.1, width, height)?;
        // `PW_RENDERFULLCONTENT` pega também conteúdo de GPU (navegadores,
        // apps modernos) e funciona com a janela coberta.
        let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
        // SAFETY: desenha a janela no DC em memória, válido e do tamanho
        // da área interna.
        let printed = unsafe { PrintWindow(h, canvas.dc, flags) }.as_bool();
        if !printed {
            // Alternativa: copiar o que está visível na tela.
            // SAFETY: mesma cópia de `capture_screen`, do DC da janela.
            unsafe {
                BitBlt(
                    canvas.dc,
                    0,
                    0,
                    width,
                    height,
                    Some(window.1),
                    0,
                    0,
                    SRCCOPY,
                )
            }
            .map_err(|e| failed("capturar a janela", e))?;
        }
        canvas.pixels()
    })
}

// ---------------------------------------------------------------------------
// Entrada simulada.

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<()> {
    // SAFETY: fatia de INPUTs inicializados; o tamanho de cada um é o da struct.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(WinError::new(
            ErrorKind::Blocked,
            "o Windows recusou a entrada simulada (tela bloqueada ou janela de administrador?)",
        ));
    }
    Ok(())
}

fn foreground() -> HWND {
    // SAFETY: consulta só de leitura.
    unsafe { GetForegroundWindow() }
}

fn bring_to_front(h: HWND) -> Result<()> {
    ensure_window(h)?;
    // SAFETY: consulta só de leitura.
    if unsafe { IsIconic(h) }.as_bool() {
        // SAFETY: restaura uma janela existente.
        let _ = unsafe { ShowWindow(h, SW_RESTORE) };
    }
    if foreground() == h {
        return Ok(());
    }
    // O Windows só deixa trocar a janela da frente quem gerou a última
    // entrada: um Alt sintético resolve na maioria dos casos.
    let _ = send(&[
        key(VK_MENU.0, 0, KEYBD_EVENT_FLAGS(0)),
        key(VK_MENU.0, 0, KEYEVENTF_KEYUP),
    ]);
    // SAFETY: pede o foco para uma janela existente.
    let _ = unsafe { SetForegroundWindow(h) };
    if foreground() != h {
        // Plano B: compartilhar a fila de entrada com a janela da frente.
        let other = {
            // SAFETY: consulta da thread dona da janela da frente.
            unsafe { GetWindowThreadProcessId(foreground(), None) }
        };
        // SAFETY: id da thread atual.
        let me = unsafe { GetCurrentThreadId() };
        // Liga e desliga a fila de entrada entre as duas threads, sempre em
        // par, e pede o foco no meio.
        // SAFETY: ids de thread válidos, obtidos acima.
        let _ = unsafe { AttachThreadInput(me, other, true) };
        // SAFETY: janela existente.
        let _ = unsafe { BringWindowToTop(h) };
        // SAFETY: janela existente.
        let _ = unsafe { SetForegroundWindow(h) };
        // SAFETY: desfaz a ligação feita acima.
        let _ = unsafe { AttachThreadInput(me, other, false) };
    }
    for _ in 0..20 {
        if foreground() == h {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(WinError::new(
        ErrorKind::Blocked,
        "o Windows não deixou trazer a janela para a frente",
    ))
}

pub fn focus(raw: isize) -> Result<()> {
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        ensure_not_self(h)?;
        bring_to_front(h)
    })
}

/// Foca a janela e a posiciona. O foco vem primeiro e o alvo é sempre o
/// HWND pedido: nada de atalho que vá para a janela que estiver na frente
/// (que poderia ser o Ultron).
pub fn place(raw: isize, p: crate::Placement) -> Result<(i32, i32, i32, i32)> {
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        // SAFETY: consulta o id do próprio processo.
        if window_pid(h) == unsafe { GetCurrentProcessId() } {
            return Err(WinError::new(
                ErrorKind::Blocked,
                "essa janela é do próprio Ultron; ele não a move",
            ));
        }
        ensure_reachable(h)?;
        if p.state != Some(crate::ShowState::Minimize) {
            bring_to_front(h)?;
        }
        match p.state {
            Some(crate::ShowState::Maximize) => {
                // SAFETY: muda o estado de uma janela existente.
                let _ = unsafe { ShowWindow(h, SW_MAXIMIZE) };
            }
            Some(crate::ShowState::Minimize) => {
                // SAFETY: muda o estado de uma janela existente.
                let _ = unsafe { ShowWindow(h, SW_MINIMIZE) };
            }
            Some(crate::ShowState::Restore) => {
                // SAFETY: muda o estado de uma janela existente.
                let _ = unsafe { ShowWindow(h, SW_RESTORE) };
            }
            None => {}
        }
        let moves = p.x.is_some() || p.y.is_some() || p.width.is_some() || p.height.is_some();
        if moves {
            // Maximizada ou minimizada, a janela ignora posição e tamanho:
            // volta ao normal antes, a menos que o estado tenha sido pedido.
            // SAFETY: consultas de leitura.
            let parked = unsafe { IsZoomed(h) }.as_bool() || unsafe { IsIconic(h) }.as_bool();
            if p.state.is_none() && parked {
                // SAFETY: restaura uma janela existente.
                let _ = unsafe { ShowWindow(h, SW_RESTORE) };
            }
            let mut rect = RECT::default();
            // SAFETY: `rect` é local e válido para escrita.
            unsafe { GetWindowRect(h, &mut rect) }.map_err(|e| failed("ler a posição", e))?;
            let x = p.x.unwrap_or(rect.left);
            let y = p.y.unwrap_or(rect.top);
            let w = p.width.unwrap_or(rect.right - rect.left).max(1);
            let ht = p.height.unwrap_or(rect.bottom - rect.top).max(1);
            // SAFETY: posiciona uma janela existente, sem trocar o foco.
            unsafe { SetWindowPos(h, None, x, y, w, ht, SWP_NOZORDER | SWP_NOACTIVATE) }
                .map_err(|e| failed("mover a janela", e))?;
        }
        let mut rect = RECT::default();
        // SAFETY: `rect` é local e válido para escrita.
        unsafe { GetWindowRect(h, &mut rect) }.map_err(|e| failed("ler a posição", e))?;
        Ok((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))
    })
}

/// Pede à janela que feche (`WM_CLOSE`), como o X da barra de título: o
/// programa pode perguntar se salva. Não depende de foco e recusa as janelas
/// do próprio Ultron, que um Alt+F4 mal direcionado fecharia.
pub fn close(raw: isize) -> Result<()> {
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        // SAFETY: consulta o id do próprio processo.
        if window_pid(h) == unsafe { GetCurrentProcessId() } {
            return Err(WinError::new(
                ErrorKind::Blocked,
                "essa janela é do próprio Ultron; ele não a fecha",
            ));
        }
        ensure_reachable(h)?;
        // SAFETY: posta uma mensagem a um HWND já validado; se a janela sumiu
        // entre a checagem e o envio, a API só falha.
        unsafe { PostMessageW(Some(h), WM_CLOSE, Default::default(), Default::default()) }
            .map_err(|e| failed("fechar a janela", e))
    })
}

/// Quem recebe um clique em (x, y) da tela: a janela de nível superior sob
/// o ponto (`None` fora de qualquer monitor).
fn root_at(x: i32, y: i32) -> Option<HWND> {
    // SAFETY: consulta só de leitura, com um POINT por valor.
    let child = unsafe { WindowFromPoint(POINT { x, y }) };
    if child.is_invalid() {
        return None;
    }
    // SAFETY: consulta só de leitura; HWND inválido devolve nulo.
    let root = unsafe { GetAncestor(child, GA_ROOT) };
    Some(if root.is_invalid() { child } else { root })
}

/// O clique em (x, y) cai na janela `h`? Vale a própria janela ou outra do
/// mesmo programa (menu aberto, lista suspensa, diálogo), nunca uma do Ultron.
fn lands_on(h: HWND, root: HWND) -> bool {
    !is_own(root) && (root == h || window_pid(root) == window_pid(h))
}

/// Descreve quem cobre o ponto, para o agente entender o bloqueio.
fn cover_name(root: HWND) -> String {
    if is_own(root) {
        return String::from("a janela do próprio Ultron");
    }
    let title = window_title(root);
    let process = process_name(window_pid(root)).unwrap_or_default();
    match (title.trim().is_empty(), process.is_empty()) {
        (true, true) => String::from("outra janela"),
        (true, false) => format!("uma janela de {process}"),
        (false, true) => format!("'{title}'"),
        (false, false) => format!("'{title}' [{process}]"),
    }
}

/// Foca a janela e clica em (x, y) da tela, só se o ponto cair nela. Se
/// outra janela cobre o ponto, tenta focar mais uma vez; persistindo, recusa
/// sem clicar (clicar ali acertaria a janela errada).
fn click_screen(h: HWND, x: i32, y: i32) -> Result<()> {
    ensure_reachable(h)?;
    ensure_not_self(h)?;
    let _lowered = OwnTopmostLowered::lower();
    bring_to_front(h)?;
    let mut target = root_at(x, y);
    if !target.is_some_and(|root| lands_on(h, root)) {
        std::thread::sleep(Duration::from_millis(150));
        // SAFETY: janela existente, conferida por `ensure_window`.
        let _ = unsafe { BringWindowToTop(h) };
        bring_to_front(h)?;
        target = root_at(x, y);
    }
    match target {
        None => {
            return Err(WinError::new(
                ErrorKind::Blocked,
                format!("o ponto ({x}, {y}) está fora da tela; nada foi clicado"),
            ));
        }
        Some(root) if !lands_on(h, root) => {
            return Err(WinError::new(
                ErrorKind::Blocked,
                format!(
                    "{} cobre esse ponto da janela; nada foi clicado. Mova ou feche o que \
                     está por cima, ou use outro elemento",
                    cover_name(root)
                ),
            ));
        }
        Some(_) => {}
    }
    // SAFETY: move o cursor para uma coordenada de tela.
    unsafe { SetCursorPos(x, y) }.map_err(|e| failed("mover o mouse", e))?;
    std::thread::sleep(Duration::from_millis(30));
    send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)])
}

pub fn click_point(raw: isize, x: i32, y: i32) -> Result<()> {
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        ensure_not_self(h)?;
        let mut point = POINT { x, y };
        // SAFETY: `point` é local e válido para leitura e escrita.
        if !unsafe { ClientToScreen(h, &mut point) }.as_bool() {
            return Err(failed("converter coordenada", "ClientToScreen"));
        }
        click_screen(h, point.x, point.y)
    })
}

pub fn type_text(raw: isize, text: &str) -> Result<()> {
    let plan = crate::typing_plan(text);
    on_thread(None, move || {
        let h = hwnd(raw);
        ensure_window(h)?;
        ensure_not_self(h)?;
        ensure_reachable(h)?;
        bring_to_front(h)?;
        std::thread::sleep(Duration::from_millis(80));
        let inputs: Vec<INPUT> = plan
            .iter()
            .flat_map(|stroke| match *stroke {
                Stroke::Key(vk) => [
                    key(vk, 0, KEYBD_EVENT_FLAGS(0)),
                    key(vk, 0, KEYEVENTF_KEYUP),
                ],
                Stroke::Unit(unit) => [
                    key(0, unit, KEYEVENTF_UNICODE),
                    key(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ],
            })
            .collect();
        // Em blocos, para o programa acompanhar.
        for chunk in inputs.chunks(64) {
            send(chunk)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    })
}

fn vk_flags(vk: u16, up: bool) -> KEYBD_EVENT_FLAGS {
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if crate::is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    flags
}

pub fn press_keys(raw: Option<isize>, chords: Vec<Chord>) -> Result<()> {
    on_thread(None, move || {
        if let Some(raw) = raw {
            let h = hwnd(raw);
            ensure_window(h)?;
            ensure_not_self(h)?;
            ensure_reachable(h)?;
            bring_to_front(h)?;
            std::thread::sleep(Duration::from_millis(80));
        } else {
            // Sem janela, as teclas vão para a da frente: nunca o Ultron.
            let front = foreground();
            if !front.is_invalid() && is_own(front) {
                return Err(WinError::new(
                    ErrorKind::Blocked,
                    "a janela da frente é o próprio Ultron; informe 'window' com a janela \
                     que deve receber as teclas",
                ));
            }
        }
        for chord in &chords {
            let mut inputs: Vec<INPUT> = chord
                .modifiers
                .iter()
                .map(|&vk| key(vk, 0, vk_flags(vk, false)))
                .collect();
            inputs.push(key(chord.key, 0, vk_flags(chord.key, false)));
            inputs.push(key(chord.key, 0, vk_flags(chord.key, true)));
            inputs.extend(
                chord
                    .modifiers
                    .iter()
                    .rev()
                    .map(|&vk| key(vk, 0, vk_flags(vk, true))),
            );
            send(&inputs)?;
            std::thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// UI Automation.

enum Progress {
    /// Elemento achado; a ação vai ser executada (pode bloquear).
    Acting(String),
    Done(Result<String>),
}

pub fn click_element(raw: isize, name: &str) -> Result<String> {
    let name = name.to_owned();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: só muda o modo de DPI desta thread.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let result =
            Com::init(COINIT_MULTITHREADED).and_then(|_com| automate_click(hwnd(raw), &name, &tx));
        let _ = tx.send(Progress::Done(result));
    });
    let lost = || WinError::new(ErrorKind::Failed, "a UI Automation parou de responder");
    match rx.recv_timeout(FIND_TIMEOUT) {
        Ok(Progress::Done(result)) => result,
        Ok(Progress::Acting(clicked)) => match rx.recv_timeout(INVOKE_TIMEOUT) {
            Ok(Progress::Done(result)) => result,
            // A ação está presa num diálogo modal que ela mesma abriu.
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(clicked),
            _ => Err(lost()),
        },
        Err(mpsc::RecvTimeoutError::Timeout) => Err(WinError::new(
            ErrorKind::Failed,
            "a busca do elemento demorou demais",
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(lost()),
    }
}

fn element_name(element: &IUIAutomationElement) -> String {
    // SAFETY: leitura de propriedade de um elemento COM válido.
    unsafe { element.CurrentName() }
        .map(|n| n.to_string())
        .unwrap_or_default()
}

fn find_element(
    uia: &IUIAutomation,
    window: &IUIAutomationElement,
    name: &str,
) -> Result<Option<IUIAutomationElement>> {
    let not_found = |e| failed("UI Automation", e);
    // Primeiro a busca exata, que a própria UI Automation faz rápido.
    let value = VARIANT::from(name);
    // SAFETY: chamadas COM com objetos válidos desta thread.
    let exact =
        unsafe { uia.CreatePropertyCondition(UIA_NamePropertyId, &value) }.map_err(not_found)?;
    // SAFETY: idem.
    if let Ok(found) = unsafe { window.FindFirst(TreeScope_Descendants, &exact) } {
        return Ok(Some(found));
    }
    // Depois, sem diferenciar maiúsculas ou por parte do nome.
    // SAFETY: idem.
    let any = unsafe { uia.CreateTrueCondition() }.map_err(not_found)?;
    // SAFETY: idem.
    let all = unsafe { window.FindAll(TreeScope_Descendants, &any) }.map_err(not_found)?;
    // SAFETY: idem.
    let count = unsafe { all.Length() }.unwrap_or(0);
    let mut elements = Vec::new();
    let mut candidates = Vec::new();
    for index in 0..count {
        // SAFETY: índice dentro de `Length`.
        let Ok(element) = (unsafe { all.GetElement(index) }) else {
            continue;
        };
        let text = element_name(&element);
        if text.is_empty() {
            continue;
        }
        // SAFETY: leitura de propriedade.
        let offscreen = unsafe { element.CurrentIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        candidates.push((text, offscreen));
        elements.push(element);
    }
    let pick = best_match(candidates.iter().map(|(n, o)| (n.as_str(), *o)), name);
    Ok(pick.map(|i| elements.swap_remove(i)))
}

/// Padrão de controle do elemento, se ele suportar.
fn pattern<T: Interface>(
    element: &IUIAutomationElement,
    id: windows::Win32::UI::Accessibility::UIA_PATTERN_ID,
) -> Option<T> {
    // SAFETY: elemento COM válido desta thread; sem suporte ao padrão a
    // chamada devolve erro em vez de um ponteiro inválido.
    unsafe { element.GetCurrentPatternAs::<T>(id) }.ok()
}

fn automate_click(h: HWND, name: &str, progress: &mpsc::Sender<Progress>) -> Result<String> {
    ensure_window(h)?;
    ensure_not_self(h)?;
    ensure_reachable(h)?;
    // SAFETY: cria o cliente da UI Automation nesta thread com COM ativo.
    let uia: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| failed("UI Automation", e))?;
    // SAFETY: HWND conferido acima; a UI Automation valida de novo.
    let window = unsafe { uia.ElementFromHandle(h) }.map_err(|e| failed("UI Automation", e))?;
    let element = find_element(&uia, &window, name)?.ok_or_else(|| {
        WinError::new(
            ErrorKind::NotFound,
            format!("elemento '{name}' não encontrado na janela"),
        )
    })?;
    let clicked = element_name(&element);
    let acting = || {
        let _ = progress.send(Progress::Acting(clicked.clone()));
    };
    let act =
        |r: windows::core::Result<()>| r.map(|()| clicked.clone()).map_err(|e| failed("ação", e));

    if let Some(p) = pattern::<IUIAutomationInvokePattern>(&element, UIA_InvokePatternId) {
        acting();
        // SAFETY: padrão válido desta thread.
        return act(unsafe { p.Invoke() });
    }
    if let Some(p) = pattern::<IUIAutomationTogglePattern>(&element, UIA_TogglePatternId) {
        acting();
        // SAFETY: padrão válido desta thread.
        return act(unsafe { p.Toggle() });
    }
    if let Some(p) =
        pattern::<IUIAutomationSelectionItemPattern>(&element, UIA_SelectionItemPatternId)
    {
        acting();
        // SAFETY: padrão válido desta thread.
        return act(unsafe { p.Select() });
    }
    if let Some(p) =
        pattern::<IUIAutomationExpandCollapsePattern>(&element, UIA_ExpandCollapsePatternId)
    {
        acting();
        // SAFETY: padrão válido desta thread.
        let expanded = unsafe { p.CurrentExpandCollapseState() }
            .is_ok_and(|s| s == ExpandCollapseState_Expanded);
        return act(if expanded {
            // SAFETY: padrão válido desta thread.
            unsafe { p.Collapse() }
        } else {
            // SAFETY: padrão válido desta thread.
            unsafe { p.Expand() }
        });
    }
    // Sem padrão de ação (links, itens de lista...): clica no centro.
    // SAFETY: leitura de propriedade.
    let rect = unsafe { element.CurrentBoundingRectangle() }
        .map_err(|e| failed("posição do elemento", e))?;
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return Err(WinError::new(
            ErrorKind::Failed,
            format!("elemento '{clicked}' não é clicável nem visível"),
        ));
    }
    click_screen(
        h,
        rect.left + (rect.right - rect.left) / 2,
        rect.top + (rect.bottom - rect.top) / 2,
    )?;
    Ok(clicked)
}

// ---------------------------------------------------------------------------
// Shell: abrir programas e listar os apps do menu Iniciar.

pub fn shell_open(target: &str, parameters: &str) -> Result<Option<u32>> {
    let target = HSTRING::from(target);
    let parameters = HSTRING::from(parameters);
    on_thread(Some(COINIT_APARTMENTTHREADED), move || {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpFile: PCWSTR(target.as_ptr()),
            lpParameters: if parameters.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(parameters.as_ptr())
            },
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` tem `cbSize` correto e as strings (`target`,
        // `parameters`) vivem até o fim desta closure.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            WinError::new(
                ErrorKind::NotFound,
                format!("o Windows não conseguiu abrir '{target}': {e}"),
            )
        })?;
        if info.hProcess.is_invalid() {
            return Ok(None);
        }
        let process = OwnedHandle(info.hProcess);
        // SAFETY: handle de processo devolvido pelo ShellExecuteEx.
        let pid = unsafe { GetProcessId(process.0) };
        Ok((pid != 0).then_some(pid))
    })
}

pub fn start_menu_apps() -> Result<Vec<StartApp>> {
    on_thread(Some(COINIT_APARTMENTTHREADED), || {
        let shell = |e| failed("menu Iniciar", e);
        // SAFETY: pasta virtual dos apps instalados, com COM ativo na thread.
        let folder: IShellItem =
            unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }
                .map_err(shell)?;
        // SAFETY: enumerador dos itens da pasta acima.
        let items: IEnumShellItems =
            unsafe { folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }.map_err(shell)?;
        let mut apps = Vec::new();
        loop {
            let mut batch: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            // SAFETY: buffer de 1 item e contador locais.
            if unsafe { items.Next(&mut batch, Some(&mut fetched)) }.is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let text = |kind: SIGDN| {
                // SAFETY: a string devolvida é liberada por `take_com_string`.
                unsafe { item.GetDisplayName(kind) }
                    .map(take_com_string)
                    .unwrap_or_default()
            };
            let (name, id) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING));
            if !name.is_empty() && !id.is_empty() {
                apps.push(StartApp { name, id });
            }
        }
        Ok(apps)
    })
}

// ---------------------------------------------------------------------------
// Sistema: volume e bloqueio.

pub fn set_volume(level: Option<f32>, muted: Option<bool>) -> Result<Volume> {
    on_thread(Some(COINIT_MULTITHREADED), move || {
        // SAFETY: cria o enumerador de dispositivos de áudio no COM desta
        // thread; a interface é liberada ao sair de escopo.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| failed("áudio", e))?;
        // SAFETY: consulta o alto-falante padrão; sem ponteiros nossos.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|e| failed("nenhum alto-falante padrão", e))?;
        // SAFETY: ativa a interface de volume do dispositivo, sem parâmetros.
        let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| failed("controle de volume", e))?;
        if let Some(level) = level {
            // SAFETY: valor já validado em 0..=1; contexto de evento nulo.
            unsafe { endpoint.SetMasterVolumeLevelScalar(level, std::ptr::null()) }
                .map_err(|e| failed("mudar o volume", e))?;
        }
        if let Some(muted) = muted {
            // SAFETY: liga ou desliga o mudo; contexto de evento nulo.
            unsafe { endpoint.SetMute(muted, std::ptr::null()) }.map_err(|e| failed("mudo", e))?;
        }
        // SAFETY: leituras simples do estado atual.
        let level = unsafe { endpoint.GetMasterVolumeLevelScalar() }
            .map_err(|e| failed("ler o volume", e))?;
        // SAFETY: ver acima.
        let muted = unsafe { endpoint.GetMute() }
            .map_err(|e| failed("ler o mudo", e))?
            .as_bool();
        Ok(Volume { level, muted })
    })
}

pub fn lock_workstation() -> Result<()> {
    // SAFETY: sem argumentos; só pede ao Windows para bloquear a sessão.
    unsafe { LockWorkStation() }.map_err(|e| failed("bloquear a sessão", e))
}

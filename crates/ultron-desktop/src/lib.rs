//! Desktop Operator do Ultron (Plano Diretor 9; TDD.md, Fase 7).

mod browser;
mod error;
mod ladder;
mod native_os;
mod os;
mod procedures;
mod screen;
mod system;

pub use browser::{BrowserAction, LocalBrowserEngine, LocalHtmlPage, browser_tool_rules};
pub use error::DesktopError;
pub use ladder::{ActionObjective, ActionRung, AvailableCapabilities, select_rung};
pub use native_os::{NativeOsOperator, find_window, parse_point, parse_ps, parse_wmctrl};
pub use os::{
    FakeOsOperator, InputTarget, OsOperator, ProcessInfo, SystemOsOperator, WindowInfo,
    system_tool_rules, validate_system_tool_call,
};
pub use procedures::{ProcedureRecorder, ProcedureStep, RecordedProcedure, replay_procedure};
pub use screen::{PixelLayout, Screenshot};
pub use system::{FakeSystemControl, NativeSystemControl, PowerAction, SystemControl, parse_wpctl};
pub use ultron_win::{Placement, ShowState};

/// Utilidades de imagem das capturas (redução, PNG, base64).
pub mod image {
    pub use crate::screen::{MAX_PIXELS, MAX_SIDE, base64, encode, fit, from_png};
}

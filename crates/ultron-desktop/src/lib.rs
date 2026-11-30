//! Desktop Operator do Ultron (Plano Diretor 9; TDD.md, Fase 7).

mod browser;
mod error;
mod ladder;
mod native_os;
mod os;
mod procedures;

pub use browser::{BrowserAction, LocalBrowserEngine, LocalHtmlPage, browser_tool_rules};
pub use error::DesktopError;
pub use ladder::{ActionObjective, ActionRung, AvailableCapabilities, select_rung};
pub use native_os::{NativeOsOperator, parse_ps, parse_tasklist, parse_wmctrl};
pub use os::{
    FakeOsOperator, OsOperator, ProcessInfo, SystemOsOperator, WindowInfo, system_tool_rules,
    validate_system_tool_call,
};
pub use procedures::{ProcedureRecorder, ProcedureStep, RecordedProcedure, replay_procedure};

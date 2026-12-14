//! Fora do Windows: toda operação devolve `Unsupported`.

use crate::{
    Capture, Chord, ErrorKind, Placement, Process, Result, StartApp, Volume, WinError, Window,
    WindowOwner,
};

fn unsupported<T>() -> Result<T> {
    Err(WinError::new(
        ErrorKind::Unsupported,
        "disponível só no Windows",
    ))
}

pub fn list_windows() -> Result<Vec<Window>> {
    unsupported()
}

pub fn window_owner(_hwnd: Option<isize>) -> Result<WindowOwner> {
    unsupported()
}

pub fn list_processes() -> Result<Vec<Process>> {
    unsupported()
}

pub fn focus(_hwnd: isize) -> Result<()> {
    unsupported()
}

pub fn place(_hwnd: isize, _placement: Placement) -> Result<(i32, i32, i32, i32)> {
    unsupported()
}

pub fn close(_hwnd: isize) -> Result<()> {
    unsupported()
}

pub fn click_point(_hwnd: isize, _x: i32, _y: i32) -> Result<()> {
    unsupported()
}

pub fn type_text(_hwnd: isize, _text: &str) -> Result<()> {
    unsupported()
}

pub fn click_element(_hwnd: isize, _name: &str) -> Result<String> {
    unsupported()
}

pub fn shell_open(_target: &str, _parameters: &str) -> Result<Option<u32>> {
    unsupported()
}

pub fn start_menu_apps() -> Result<Vec<StartApp>> {
    unsupported()
}

pub fn capture_screen() -> Result<Capture> {
    unsupported()
}

pub fn capture_window(_hwnd: isize) -> Result<Capture> {
    unsupported()
}

pub fn press_keys(_hwnd: Option<isize>, _chords: Vec<Chord>) -> Result<()> {
    unsupported()
}

pub fn set_volume(_level: Option<f32>, _muted: Option<bool>) -> Result<Volume> {
    unsupported()
}

pub fn lock_workstation() -> Result<()> {
    unsupported()
}

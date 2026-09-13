//! The subject display window: built from its `tauri.conf.json` entry,
//! placed at the origin of the chosen monitor, then made fullscreen
//! (fullscreen targets the window's current monitor).

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "subject";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectWindowStatus {
    pub visible: bool,
    pub monitor: Option<usize>,
    pub note: Option<String>,
}

/// The requested monitor if it exists, else the first non-primary one.
pub fn pick_monitor(monitors: &[MonitorInfo], requested: Option<usize>) -> Option<usize> {
    if let Some(i) = requested.filter(|i| *i < monitors.len()) {
        return Some(i);
    }
    monitors.iter().find(|m| !m.is_primary).map(|m| m.index)
}

pub fn monitors(app: &AppHandle) -> Result<Vec<MonitorInfo>, String> {
    let primary = app.primary_monitor().map_err(|e| e.to_string())?;
    let primary_position = primary.as_ref().map(|m| *m.position());
    let list = app.available_monitors().map_err(|e| e.to_string())?;
    Ok(list
        .iter()
        .enumerate()
        .map(|(index, m)| MonitorInfo {
            index,
            name: m
                .name()
                .cloned()
                .unwrap_or_else(|| format!("Monitor {}", index + 1)),
            is_primary: primary_position == Some(*m.position()),
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
        })
        .collect())
}

fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window(LABEL) {
        return Ok(existing);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == LABEL)
        .cloned()
        .ok_or("tauri.conf.json has no 'subject' window")?;
    WebviewWindowBuilder::from_config(app, &config)
        .and_then(|b| b.build())
        .map_err(|e| e.to_string())
}

/// Create if needed, place, fullscreen, hide the cursor. With one monitor
/// and no explicit choice the window stays hidden.
pub fn show(app: &AppHandle, requested: Option<usize>) -> Result<SubjectWindowStatus, String> {
    let win = window(app)?;
    let monitors = monitors(app)?;
    let err = |e: tauri::Error| e.to_string();
    let Some(index) = pick_monitor(&monitors, requested) else {
        win.hide().map_err(err)?;
        return Ok(SubjectWindowStatus {
            visible: false,
            monitor: None,
            note: Some("Only one monitor is connected; the subject display stays hidden.".into()),
        });
    };
    let m = &monitors[index];
    win.set_fullscreen(false).map_err(err)?;
    win.set_position(PhysicalPosition::new(m.x, m.y))
        .map_err(err)?;
    win.show().map_err(err)?;
    win.set_fullscreen(true).map_err(err)?;
    win.set_cursor_visible(false).map_err(err)?;
    Ok(SubjectWindowStatus {
        visible: true,
        monitor: Some(index),
        note: None,
    })
}

pub fn hide(app: &AppHandle) -> Result<SubjectWindowStatus, String> {
    if let Some(win) = app.get_webview_window(LABEL) {
        win.hide().map_err(|e| e.to_string())?;
    }
    Ok(SubjectWindowStatus {
        visible: false,
        monitor: None,
        note: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(index: usize, is_primary: bool) -> MonitorInfo {
        MonitorInfo {
            index,
            name: format!("m{index}"),
            is_primary,
            x: index as i32 * 1920,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn picks_the_first_non_primary_monitor() {
        let two = [monitor(0, true), monitor(1, false)];
        assert_eq!(pick_monitor(&two, None), Some(1));
        let primary_second = [monitor(0, false), monitor(1, true)];
        assert_eq!(pick_monitor(&primary_second, None), Some(0));
    }

    #[test]
    fn one_monitor_means_no_placement_unless_requested() {
        let one = [monitor(0, true)];
        assert_eq!(pick_monitor(&one, None), None);
        assert_eq!(pick_monitor(&one, Some(0)), Some(0));
        assert_eq!(pick_monitor(&one, Some(3)), None);
    }
}

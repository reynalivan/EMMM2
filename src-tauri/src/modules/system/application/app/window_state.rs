//! Main window bounds persistence with multi-monitor work-area clamping.

use crate::platform::fs::atomic_file::atomic_write;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::sync::{Arc, Mutex};
#[cfg(not(test))]
use tauri::Manager;

const WINDOW_STATE_FILENAME: &str = "window-state.json";
const MIN_WINDOW_WIDTH: u32 = 800;
const MIN_WINDOW_HEIGHT: u32 = 520;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl MonitorWorkArea {
    fn contains_point(self, px: i32, py: i32) -> bool {
        let right = self.x.saturating_add(self.width as i32);
        let bottom = self.y.saturating_add(self.height as i32);
        px >= self.x && px < right && py >= self.y && py < bottom
    }

    fn clamp_state(self, state: SavedWindowState) -> SavedWindowState {
        let min_w = MIN_WINDOW_WIDTH.min(self.width);
        let min_h = MIN_WINDOW_HEIGHT.min(self.height);
        let width = state.width.clamp(min_w, self.width);
        let height = state.height.clamp(min_h, self.height);

        let max_x = self
            .x
            .saturating_add((self.width.saturating_sub(width)) as i32);
        let max_y = self
            .y
            .saturating_add((self.height.saturating_sub(height)) as i32);
        let x = state.x.clamp(self.x, max_x.max(self.x));
        let y = state.y.clamp(self.y, max_y.max(self.y));

        SavedWindowState {
            x,
            y,
            width,
            height,
            maximized: state.maximized,
        }
    }

    fn center_state(self, state: SavedWindowState) -> SavedWindowState {
        let min_w = MIN_WINDOW_WIDTH.min(self.width);
        let min_h = MIN_WINDOW_HEIGHT.min(self.height);
        let width = state.width.clamp(min_w, self.width);
        let height = state.height.clamp(min_h, self.height);
        let x = self
            .x
            .saturating_add(((self.width.saturating_sub(width)) / 2) as i32);
        let y = self
            .y
            .saturating_add(((self.height.saturating_sub(height)) / 2) as i32);
        SavedWindowState {
            x,
            y,
            width,
            height,
            maximized: state.maximized,
        }
    }
}

/// Validates and clamps a saved window state against available monitor work areas.
/// Re-centers on the first monitor when the saved position falls off-screen.
pub fn resolve_restored_window_state(
    saved: SavedWindowState,
    monitors: &[MonitorWorkArea],
) -> Option<SavedWindowState> {
    if saved.width == 0 || saved.height == 0 {
        return None;
    }
    let primary = *monitors.first()?;
    let center_x = saved.x.saturating_add((saved.width / 2) as i32);
    let center_y = saved.y.saturating_add((saved.height / 2) as i32);

    if let Some(target) = monitors
        .iter()
        .copied()
        .find(|m| m.width > 0 && m.height > 0 && m.contains_point(center_x, center_y))
    {
        return Some(target.clamp_state(saved));
    }

    if let Some(target) = monitors
        .iter()
        .copied()
        .find(|m| m.width > 0 && m.height > 0 && m.contains_point(saved.x, saved.y))
    {
        return Some(target.clamp_state(saved));
    }

    if primary.width == 0 || primary.height == 0 {
        return None;
    }
    Some(primary.center_state(saved))
}

pub fn load_window_state(path: &Path) -> Option<SavedWindowState> {
    let raw = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<SavedWindowState>(&raw) {
        Ok(state) if state.width > 0 && state.height > 0 => Some(state),
        Ok(_) => None,
        Err(error) => {
            log::warn!(
                "Ignoring malformed window state at {}: {error}",
                path.display()
            );
            None
        }
    }
}

pub fn save_window_state(path: &Path, state: &SavedWindowState) {
    if state.width == 0 || state.height == 0 {
        return;
    }
    let Ok(bytes) = serde_json::to_vec_pretty(state) else {
        return;
    };
    if let Err(error) = atomic_write(path, &bytes) {
        log::warn!(
            "Could not persist window state to {}: {error}",
            path.display()
        );
    }
}

#[cfg(any(not(test), test))]
fn state_file_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(WINDOW_STATE_FILENAME)
}

#[cfg(not(test))]
#[derive(Default)]
struct WindowTrackState {
    last_state: Option<SavedWindowState>,
    saved_on_close: bool,
}

fn should_capture_normal_bounds(is_minimized: bool, is_fullscreen: bool) -> bool {
    !is_minimized && !is_fullscreen
}

#[cfg(not(test))]
fn capture_normal_state(window: &tauri::WebviewWindow, current: &mut Option<SavedWindowState>) {
    let is_minimized = window.is_minimized().unwrap_or(false);
    let is_fullscreen = window.is_fullscreen().unwrap_or(false);
    if !should_capture_normal_bounds(is_minimized, is_fullscreen) {
        return;
    }
    let is_maximized = window.is_maximized().unwrap_or(false);
    if is_maximized {
        if let Some(state) = current.as_mut() {
            state.maximized = true;
        }
        return;
    }
    if let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) {
        if size.width > 0 && size.height > 0 {
            *current = Some(SavedWindowState {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized: false,
            });
        }
    }
}

/// Restores saved bounds for the `"main"` window (clamped to active monitor work areas)
/// and installs a lightweight listener that persists bounds atomically on close.
#[cfg(not(test))]
pub fn restore_and_track_main_window(app_handle: &tauri::AppHandle) {
    let Some(window) = app_handle.get_webview_window("main") else {
        return;
    };
    let Ok(app_data_dir) = app_handle.path().app_data_dir() else {
        super::bootstrap::center_window_if_offscreen(app_handle);
        let _ = window.show();
        return;
    };
    let path = state_file_path(&app_data_dir);

    let monitors: Vec<MonitorWorkArea> = window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|monitor| {
            let area = monitor.work_area();
            MonitorWorkArea {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width,
                height: area.size.height,
            }
        })
        .collect();

    let mut initial_state = None;
    if let Some(saved) = load_window_state(&path) {
        if let Some(resolved) = resolve_restored_window_state(saved, &monitors) {
            let _ = window.set_size(tauri::PhysicalSize::new(resolved.width, resolved.height));
            let _ = window.set_position(tauri::PhysicalPosition::new(resolved.x, resolved.y));
            if resolved.maximized {
                let _ = window.maximize();
            }
            initial_state = Some(resolved);
        }
    }

    if initial_state.is_none() {
        super::bootstrap::center_window_if_offscreen(app_handle);
        capture_normal_state(&window, &mut initial_state);
    }

    let _ = window.show();

    let tracked = Arc::new(Mutex::new(WindowTrackState {
        last_state: initial_state,
        saved_on_close: false,
    }));
    let event_window = window.clone();
    let event_tracked = Arc::clone(&tracked);
    let event_path = path.clone();

    window.on_window_event(move |event| match event {
        tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
            if let Ok(mut guard) = event_tracked.lock() {
                capture_normal_state(&event_window, &mut guard.last_state);
            }
        }
        tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed => {
            if super::readonly_audit::is_active() {
                return;
            }
            if let Ok(mut guard) = event_tracked.lock() {
                if guard.saved_on_close {
                    return;
                }
                capture_normal_state(&event_window, &mut guard.last_state);
                if let Some(state) = guard.last_state {
                    save_window_state(&event_path, &state);
                    guard.saved_on_close = true;
                }
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_valid_bounds_inside_matching_monitor() {
        let monitors = [
            MonitorWorkArea {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            },
            MonitorWorkArea {
                x: 1920,
                y: 0,
                width: 2560,
                height: 1400,
            },
        ];
        let saved = SavedWindowState {
            x: 2100,
            y: 120,
            width: 1440,
            height: 900,
            maximized: true,
        };
        assert_eq!(resolve_restored_window_state(saved, &monitors), Some(saved));
    }

    #[test]
    fn recenters_on_primary_when_saved_monitor_is_disconnected() {
        let monitors = [MonitorWorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        }];
        let saved = SavedWindowState {
            x: 2600,
            y: 100,
            width: 1280,
            height: 800,
            maximized: false,
        };
        assert_eq!(
            resolve_restored_window_state(saved, &monitors),
            Some(SavedWindowState {
                x: 320,
                y: 120,
                width: 1280,
                height: 800,
                maximized: false,
            })
        );
    }

    #[test]
    fn clamps_oversized_and_edge_overflow_window_to_work_area() {
        let monitors = [MonitorWorkArea {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
        }];
        let saved = SavedWindowState {
            x: -200,
            y: 20,
            width: 1800,
            height: 1000,
            maximized: false,
        };
        assert_eq!(
            resolve_restored_window_state(saved, &monitors),
            Some(SavedWindowState {
                x: 0,
                y: 0,
                width: 1366,
                height: 728,
                maximized: false,
            })
        );
    }

    #[test]
    fn rejects_zero_dimensions_and_empty_monitors() {
        let monitor = [MonitorWorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        }];
        let zero = SavedWindowState {
            x: 10,
            y: 10,
            width: 0,
            height: 600,
            maximized: false,
        };
        assert_eq!(resolve_restored_window_state(zero, &monitor), None);
        assert_eq!(
            resolve_restored_window_state(
                SavedWindowState {
                    x: 10,
                    y: 10,
                    width: 1000,
                    height: 700,
                    maximized: false
                },
                &[]
            ),
            None
        );
    }

    #[test]
    fn persists_and_reloads_window_state_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = state_file_path(dir.path());
        assert_eq!(load_window_state(&path), None);

        let state = SavedWindowState {
            x: 120,
            y: 80,
            width: 1400,
            height: 860,
            maximized: false,
        };
        save_window_state(&path, &state);
        assert_eq!(load_window_state(&path), Some(state));

        std::fs::write(&path, "{not valid json").expect("corrupt write");
        assert_eq!(load_window_state(&path), None);
    }

    #[test]
    fn skips_bounds_capture_when_minimized_or_fullscreen() {
        assert!(should_capture_normal_bounds(false, false));
        assert!(!should_capture_normal_bounds(true, false));
        assert!(!should_capture_normal_bounds(false, true));
        assert!(!should_capture_normal_bounds(true, true));
    }
}

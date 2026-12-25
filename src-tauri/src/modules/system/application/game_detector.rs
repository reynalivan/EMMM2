//! Small OS-backed detector shared by runtime hotkeys and overlay maintenance.
//!
//! The detector has one source of truth for the active game's executable. This
//! prevents the hotkey path and generation cleanup path from making different
//! decisions about which process is the game.

use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
const MAX_PROCESS_IMAGE_PATH_UNITS: usize = 32_768;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundProcess {
    pub executable_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameWindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

#[cfg(any(target_os = "windows", test))]
fn positive_extent(start: i32, end: i32) -> Option<u32> {
    u32::try_from(end.checked_sub(start)?)
        .ok()
        .filter(|extent| *extent > 0)
}

pub fn is_game_focused(game_exe: Option<&Path>) -> bool {
    let Some(expected_path) = game_exe else {
        return false;
    };
    foreground_process()
        .is_some_and(|process| same_executable_path(&process.executable_path, expected_path))
}

pub fn focused_game_window(game_exe: Option<&Path>) -> Option<GameWindowGeometry> {
    let expected_path = game_exe?;
    let (process, geometry) = foreground_window()?;
    same_executable_path(&process.executable_path, expected_path).then_some(geometry)
}

pub fn is_game_running(game_exe: Option<&Path>) -> bool {
    let Some(expected_path) = game_exe else {
        return false;
    };

    running_executables()
        .iter()
        .any(|path| same_executable_path(path, expected_path))
}

/// Returns the ID of the configured game whose executable currently owns the
/// foreground window, if any.
pub fn foreground_game_id<'a>(
    games: impl IntoIterator<Item = (&'a str, Option<&'a Path>)>,
) -> Option<String> {
    let process = foreground_process()?;
    let entries: Vec<(&str, &Path)> = games
        .into_iter()
        .filter_map(|(id, exe)| exe.map(|path| (id, path)))
        .collect();
    match_foreground_game_id(&entries, &process.executable_path)
}

fn match_foreground_game_id(games: &[(&str, &Path)], foreground_exe: &Path) -> Option<String> {
    games
        .iter()
        .find(|(_, expected_path)| same_executable_path(foreground_exe, expected_path))
        .map(|(id, _)| (*id).to_string())
}

/// Returns the IDs of all games whose resolved executable is currently running,
/// scanning the OS process table once instead of per game.
pub fn running_game_ids<'a>(
    games: impl IntoIterator<Item = (&'a str, Option<&'a Path>)>,
) -> std::collections::HashSet<String> {
    let entries: Vec<(&str, &Path)> = games
        .into_iter()
        .filter_map(|(id, exe)| exe.map(|path| (id, path)))
        .collect();
    if entries.is_empty() {
        return std::collections::HashSet::new();
    }
    let running = running_executables();
    match_running_game_ids(&entries, &running)
}

fn running_executables() -> Vec<PathBuf> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
    );
    system
        .processes()
        .values()
        .filter_map(|process| process.exe().map(Path::to_path_buf))
        .collect()
}

fn match_running_game_ids(
    games: &[(&str, &Path)],
    running_exes: &[PathBuf],
) -> std::collections::HashSet<String> {
    games
        .iter()
        .filter(|(_, expected_path)| {
            running_exes
                .iter()
                .any(|actual| same_executable_path(actual, expected_path))
        })
        .map(|(id, _)| (*id).to_string())
        .collect()
}

fn same_executable_path(actual: &Path, expected: &Path) -> bool {
    if let (Some(actual_identity), Some(expected_identity)) = (
        crate::platform::fs::file_utils::filesystem_identity(actual),
        crate::platform::fs::file_utils::filesystem_identity(expected),
    ) {
        if actual_identity != expected_identity {
            return false;
        }
        let Some((actual, expected)) = actual.canonicalize().ok().zip(expected.canonicalize().ok())
        else {
            return false;
        };
        return actual
            .parent()
            .zip(expected.parent())
            .is_some_and(|(actual, expected)| canonical_paths_equal(actual, expected));
    }
    canonical_paths_equal(actual, expected)
}

fn canonical_paths_equal(actual: &Path, expected: &Path) -> bool {
    let actual = actual
        .canonicalize()
        .unwrap_or_else(|_| actual.to_path_buf());
    let expected = expected
        .canonicalize()
        .unwrap_or_else(|_| expected.to_path_buf());

    #[cfg(target_os = "windows")]
    {
        actual
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    }
    #[cfg(not(target_os = "windows"))]
    {
        actual == expected
    }
}

#[cfg(target_os = "windows")]
fn foreground_process() -> Option<ForegroundProcess> {
    foreground_window().map(|(process, _)| process)
}

#[cfg(target_os = "windows")]
fn foreground_window() -> Option<(ForegroundProcess, GameWindowGeometry)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || IsIconic(hwnd) != 0 {
            return None;
        }

        let mut pid = 0_u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }

        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }

        let mut buffer = vec![0_u16; MAX_PROCESS_IMAGE_PATH_UNITS];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if read == 0 || length == 0 {
            return None;
        }

        buffer.truncate(length as usize);
        let path = String::from_utf16(&buffer).ok()?;
        let mut client = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut client) == 0 {
            return None;
        }
        let mut origin = windows_sys::Win32::Foundation::POINT {
            x: client.left,
            y: client.top,
        };
        if ClientToScreen(hwnd, &mut origin) == 0 {
            return None;
        }
        let client_right = origin
            .x
            .saturating_add(client.right.saturating_sub(client.left));
        let client_bottom = origin
            .y
            .saturating_add(client.bottom.saturating_sub(client.top));
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        if monitor.is_null() || GetMonitorInfoW(monitor, &mut monitor_info) == 0 {
            return None;
        }
        let left = origin.x.max(monitor_info.rcWork.left);
        let top = origin.y.max(monitor_info.rcWork.top);
        let right = client_right.min(monitor_info.rcWork.right);
        let bottom = client_bottom.min(monitor_info.rcWork.bottom);
        let width = positive_extent(left, right)?;
        let height = positive_extent(top, bottom)?;
        let dpi = GetDpiForWindow(hwnd);
        let scale_factor = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
        Some((
            ForegroundProcess {
                executable_path: PathBuf::from(path),
            },
            GameWindowGeometry {
                x: left,
                y: top,
                width,
                height,
                scale_factor,
            },
        ))
    }
}

#[cfg(not(target_os = "windows"))]
fn foreground_process() -> Option<ForegroundProcess> {
    None
}

#[cfg(not(target_os = "windows"))]
fn foreground_window() -> Option<(ForegroundProcess, GameWindowGeometry)> {
    None
}

/// Attempts to focus the running game window and returns the previous foreground
/// HWND (as `isize`) when focus actually changed so the caller can restore it.
#[cfg(target_os = "windows")]
pub fn focus_game_window(game_exe: Option<&Path>) -> Option<isize> {
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetForegroundWindow, GetWindow, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
    };

    struct SearchState<'a> {
        expected_path: &'a Path,
        found: HWND,
        found_area: i64,
        found_unowned: bool,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let state = &mut *(lparam as *mut SearchState<'_>);
            let mut pid = 0_u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return 1;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return 1;
            }
            let mut buffer = vec![0_u16; MAX_PROCESS_IMAGE_PATH_UNITS];
            let mut length = buffer.len() as u32;
            let read = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
            CloseHandle(process);
            if read == 0 || length == 0 {
                return 1;
            }
            buffer.truncate(length as usize);
            if let Ok(path_str) = String::from_utf16(&buffer) {
                if same_executable_path(Path::new(&path_str), state.expected_path) {
                    let unowned = GetWindow(hwnd, GW_OWNER).is_null();
                    let mut rect = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let area = if IsIconic(hwnd) != 0 {
                        1
                    } else if GetClientRect(hwnd, &mut rect) != 0 {
                        i64::from((rect.right - rect.left).max(0))
                            * i64::from((rect.bottom - rect.top).max(0))
                    } else {
                        0
                    };
                    let better = state.found.is_null()
                        || (unowned && !state.found_unowned)
                        || (unowned == state.found_unowned && area > state.found_area);
                    if better {
                        state.found = hwnd;
                        state.found_area = area;
                        state.found_unowned = unowned;
                    }
                }
            }
            1
        }
    }

    let expected_path = game_exe?;
    unsafe {
        let prev = GetForegroundWindow();
        let mut state = SearchState {
            expected_path,
            found: std::ptr::null_mut(),
            found_area: -1,
            found_unowned: false,
        };
        EnumWindows(
            Some(enum_proc),
            (&mut state as *mut SearchState<'_>) as LPARAM,
        );
        if state.found.is_null() || state.found == prev {
            return None;
        }
        if IsIconic(state.found) != 0 {
            ShowWindow(state.found, SW_RESTORE);
        }
        if SetForegroundWindow(state.found) == 0 {
            return None;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < deadline {
            if GetForegroundWindow() == state.found {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        (!prev.is_null()).then_some(prev as isize)
    }
}

#[cfg(target_os = "windows")]
pub fn restore_foreground_window(hwnd_raw: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        if IsWindow(hwnd) != 0 {
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn focus_game_window(_game_exe: Option<&Path>) -> Option<isize> {
    None
}

#[cfg(not(target_os = "windows"))]
pub fn restore_foreground_window(_hwnd_raw: isize) {}

#[cfg(test)]
mod tests {
    use super::{positive_extent, same_executable_path};
    use std::path::Path;

    #[test]
    fn visible_window_extent_rejects_disjoint_empty_and_overflowing_bounds() {
        assert_eq!(positive_extent(-100, 200), Some(300));
        assert_eq!(positive_extent(0, -400), None);
        assert_eq!(positive_extent(20, 20), None);
        assert_eq!(positive_extent(i32::MIN, i32::MAX), None);
    }

    #[test]
    fn process_matching_rejects_a_same_named_executable_in_another_directory() {
        assert!(!same_executable_path(
            Path::new("C:/Tools/Game.exe"),
            Path::new("C:/Games/Game.exe")
        ));
    }

    #[test]
    fn process_matching_uses_native_identity_for_existing_file_aliases() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("game.exe");
        let alias = temp.path().join("alias.exe");
        std::fs::write(&executable, []).unwrap();
        std::fs::hard_link(&executable, &alias).unwrap();
        assert!(same_executable_path(&executable, &alias));
        let other_install = temp.path().join("other-installation");
        std::fs::create_dir(&other_install).unwrap();
        let other_install_executable = other_install.join("game.exe");
        std::fs::hard_link(&executable, &other_install_executable).unwrap();
        assert!(!same_executable_path(
            &executable,
            &other_install_executable
        ));
        let other = temp.path().join("other.exe");
        std::fs::write(&other, []).unwrap();
        assert!(!same_executable_path(&executable, &other));
    }

    #[test]
    fn match_running_game_ids_only_returns_games_with_matching_running_executable() {
        let games = [
            ("gimi", Path::new("C:/Games/Genshin/GenshinImpact.exe")),
            ("zzmi", Path::new("C:/Games/ZZZ/ZenlessZoneZero.exe")),
            ("other", Path::new("C:/Other/GenshinImpact.exe")),
        ];
        let running = vec![std::path::PathBuf::from(
            "C:/Games/Genshin/GenshinImpact.exe",
        )];
        let matched = super::match_running_game_ids(&games, &running);
        assert!(matched.contains("gimi"));
        assert!(!matched.contains("zzmi"));
        assert!(!matched.contains("other"));
        assert_eq!(matched.len(), 1);
    }

    #[test]
    fn match_foreground_game_id_matches_case_insensitively_and_rejects_other_dirs() {
        let games = [
            ("gimi", Path::new("C:/Games/Genshin/GenshinImpact.exe")),
            ("zzmi", Path::new("C:/Games/ZZZ/ZenlessZoneZero.exe")),
        ];
        assert_eq!(
            super::match_foreground_game_id(
                &games,
                Path::new("C:/Games/Genshin/GenshinImpact.exe")
            ),
            Some("gimi".to_string())
        );
        #[cfg(target_os = "windows")]
        assert_eq!(
            super::match_foreground_game_id(&games, Path::new("c:/games/zzz/zenlesszonezero.exe")),
            Some("zzmi".to_string())
        );
        assert_eq!(
            super::match_foreground_game_id(&games, Path::new("C:/Tools/GenshinImpact.exe")),
            None
        );
    }
}

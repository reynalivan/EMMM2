//! Optional Windows system tray icon and minimize/close-to-tray lifecycle.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::modules::automation::api::gamepad::GamepadRuntimeState;
use crate::modules::settings::api::config::ConfigService;

const TRAY_ID: &str = "emmm-main-tray";
const MENU_SHOW_ID: &str = "tray_show_main";
const MENU_OVERLAY_ID: &str = "tray_toggle_overlay";
const MENU_RESET_OVERLAY_ID: &str = "tray_reset_overlay_position";
const MENU_SAFE_MODE_ID: &str = "tray_safe_mode";
const MENU_QUIT_ID: &str = "tray_quit";

#[derive(Default)]
pub struct TrayRuntimeState {
    pub allow_exit: AtomicBool,
}

pub fn restore_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn should_hide_on_close(app: &AppHandle) -> bool {
    let allow_exit = app
        .try_state::<TrayRuntimeState>()
        .is_some_and(|s| s.allow_exit.load(Ordering::Acquire));
    if allow_exit {
        return false;
    }
    app.try_state::<ConfigService>()
        .is_some_and(|cfg| cfg.get_settings().tray.close_to_tray)
}

pub fn should_hide_on_minimize(app: &AppHandle) -> bool {
    app.try_state::<ConfigService>()
        .is_some_and(|cfg| cfg.get_settings().tray.minimize_to_tray)
}

fn localized_labels(
    lang: &str,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match lang {
        "id" => (
            "Tampilkan / Fokus EMMM",
            "Toggle Overlay In-Game",
            "Reset Posisi Overlay",
            "Safe Mode Aktif",
            "Keluar EMMM",
        ),
        "zh" => (
            "显示 / 聚焦 EMMM",
            "切换游戏内浮窗",
            "重置浮窗位置",
            "安全模式已启用",
            "退出 EMMM",
        ),
        "ko" => (
            "EMMM 표시 / 포커스",
            "인게임 오버레이 전환",
            "오버레이 위치 초기화",
            "안전 모드 활성화됨",
            "EMMM 종료",
        ),
        "ja" => (
            "EMMM を表示 / フォーカス",
            "ゲーム内オーバーレイ切替",
            "オーバーレイ位置をリセット",
            "セーフモード有効",
            "EMMM を終了",
        ),
        _ => (
            "Show / Focus EMMM",
            "Toggle In-Game Overlay",
            "Reset Overlay Position",
            "Safe Mode Active",
            "Quit EMMM",
        ),
    }
}

/// Synchronize the tray icon presence and menu labels with current settings.
pub fn sync_tray(app: &AppHandle) {
    let Some(cfg) = app.try_state::<ConfigService>() else {
        return;
    };
    let settings = cfg.get_settings();
    if !settings.tray.should_show_tray() {
        let _ = app.remove_tray_by_id(TRAY_ID);
        return;
    }

    let (show_lbl, overlay_lbl, reset_overlay_lbl, safe_lbl, quit_lbl) =
        localized_labels(&settings.language);
    let safe_active = settings
        .active_game_id
        .as_deref()
        .is_some_and(|id| settings.safety.runtime_safe_mode_for(id));

    let Ok(show_item) = MenuItem::with_id(app, MENU_SHOW_ID, show_lbl, true, None::<&str>) else {
        return;
    };
    let Ok(overlay_item) = MenuItem::with_id(
        app,
        MENU_OVERLAY_ID,
        overlay_lbl,
        settings.overlay.enabled,
        None::<&str>,
    ) else {
        return;
    };
    let Ok(reset_overlay_item) = MenuItem::with_id(
        app,
        MENU_RESET_OVERLAY_ID,
        reset_overlay_lbl,
        true,
        None::<&str>,
    ) else {
        return;
    };
    let Ok(quit_item) = MenuItem::with_id(app, MENU_QUIT_ID, quit_lbl, true, None::<&str>) else {
        return;
    };
    let Ok(sep1) = PredefinedMenuItem::separator(app) else {
        return;
    };
    let menu = if safe_active {
        let Ok(safe_item) =
            MenuItem::with_id(app, MENU_SAFE_MODE_ID, safe_lbl, false, None::<&str>)
        else {
            return;
        };
        let Ok(sep2) = PredefinedMenuItem::separator(app) else {
            return;
        };
        Menu::with_items(
            app,
            &[
                &show_item,
                &overlay_item,
                &reset_overlay_item,
                &sep1,
                &safe_item,
                &sep2,
                &quit_item,
            ],
        )
    } else {
        Menu::with_items(
            app,
            &[
                &show_item,
                &overlay_item,
                &reset_overlay_item,
                &sep1,
                &quit_item,
            ],
        )
    };
    let Ok(menu) = menu else {
        return;
    };

    if let Some(existing) = app.tray_by_id(TRAY_ID) {
        let _ = existing.set_menu(Some(menu));
        return;
    }

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("EMMM")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id.as_ref() {
            MENU_SHOW_ID => restore_main_window(app_handle),
            MENU_OVERLAY_ID => {
                let _ = crate::modules::automation::api::toggle_overlay_from_tray(app_handle);
            }
            MENU_RESET_OVERLAY_ID => {
                let _ = crate::modules::automation::api::reset_overlay_position(app_handle);
            }
            MENU_QUIT_ID => {
                if let Some(tray_state) = app_handle.try_state::<TrayRuntimeState>() {
                    tray_state.allow_exit.store(true, Ordering::Release);
                }
                if let Some(gp) = app_handle.try_state::<GamepadRuntimeState>() {
                    gp.stop_flag.store(true, Ordering::Release);
                }
                let _ = app_handle.remove_tray_by_id(TRAY_ID);
                app_handle.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    if let Err(err) = builder.build(app) {
        log::warn!("Could not initialize system tray icon: {err}");
    }
}

pub fn remove_tray(app: &AppHandle) {
    let _ = app.remove_tray_by_id(TRAY_ID);
}

#[cfg(test)]
mod tests {
    use crate::modules::settings::api::config::TrayConfig;

    #[test]
    fn tray_visibility_invariant_requires_icon_whenever_hide_enabled() {
        assert!(!TrayConfig::default().should_show_tray());
        assert!(TrayConfig {
            show_tray_icon: true,
            minimize_to_tray: false,
            close_to_tray: false,
            os_notifications_enabled: true,
        }
        .should_show_tray());
        assert!(TrayConfig {
            show_tray_icon: false,
            minimize_to_tray: true,
            close_to_tray: false,
            os_notifications_enabled: true,
        }
        .should_show_tray());
        assert!(TrayConfig {
            show_tray_icon: false,
            minimize_to_tray: false,
            close_to_tray: true,
            os_notifications_enabled: true,
        }
        .should_show_tray());
    }
}

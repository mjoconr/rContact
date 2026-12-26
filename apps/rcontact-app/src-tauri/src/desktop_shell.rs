//! Desktop close-to-tray: hiding the window keeps the process (and vault
//! auto-lock) running. The app really exits only from File → Exit/Quit, the
//! macOS app-menu Quit / Cmd+Q, or Quit on the tray / menu-bar icon.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow, Window, WindowEvent};

/// Set when the user (or the updater) asked the process to exit, so the next
/// close request is allowed to destroy the window.
static QUITTING: AtomicBool = AtomicBool::new(false);

const TRAY_SHOW: &str = "tray-show";
const TRAY_QUIT: &str = "tray-quit";
#[cfg(not(target_os = "macos"))]
const FILE_QUIT: &str = "file-quit";

/// Native menu: macOS keeps the usual app / Edit / Window items (Quit really
/// exits). Windows and Linux get File → Exit/Quit so there is a menu path out.
pub fn app_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    #[cfg(target_os = "macos")]
    {
        macos_menu(app)
    }
    #[cfg(not(target_os = "macos"))]
    {
        windows_linux_menu(app)
    }
}

#[cfg(target_os = "macos")]
fn macos_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let app_menu = Submenu::with_items(
        app,
        "rContact",
        true,
        &[
            &PredefinedMenuItem::about(app, None, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[&PredefinedMenuItem::close_window(app, None)?],
    )?;
    let edit = edit_menu(app)?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &window])
}

#[cfg(not(target_os = "macos"))]
fn windows_linux_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let quit_label = if cfg!(target_os = "windows") {
        "Exit"
    } else {
        "Quit"
    };
    let quit = MenuItem::with_id(app, FILE_QUIT, quit_label, true, None::<&str>)?;
    let file = Submenu::with_items(app, "File", true, &[&quit])?;
    let edit = edit_menu(app)?;
    Menu::with_items(app, &[&file, &edit])
}

fn edit_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Submenu<R>> {
    Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )
}

/// Tray / menu-bar icon using the bundled app icon. Show and Quit are on the
/// menu; a left click shows and focuses the main window where the OS delivers
/// click events (Linux AppIndicator typically does not).
pub fn setup_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, TRAY_SHOW, "Show", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, TRAY_QUIT, "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::new()
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("rContact")
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        TRAY_SHOW => show_main_window(app),
        TRAY_QUIT => request_quit(app),
        #[cfg(not(target_os = "macos"))]
        FILE_QUIT => request_quit(app),
        _ => {}
    }
}

/// Close (X / red button / File → Close) hides the window. A real quit is
/// allowed through so the process can exit.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if QUITTING.load(Ordering::SeqCst) {
            return;
        }
        api.prevent_close();
        let _ = window.hide();
    }
}

pub fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: &tauri::RunEvent) {
    match event {
        // Quit, restart and updater relaunch all land here. Mark quitting so
        // CloseRequested does not hide-and-prevent while the process is leaving.
        tauri::RunEvent::ExitRequested { .. } => {
            QUITTING.store(true, Ordering::SeqCst);
        }
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => {
            show_main_window(app);
        }
        _ => {
            #[cfg(not(target_os = "macos"))]
            let _ = app;
        }
    }
}

fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    QUITTING.store(true, Ordering::SeqCst);
    app.exit(0);
}

fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
    }
    if let Some(window) = app.get_webview_window("main") {
        reveal(&window);
    }
}

fn reveal<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

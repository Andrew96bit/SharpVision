use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{
        mpsc::{self, Sender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    Manager, State, WebviewWindow, WindowEvent,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE},
    Graphics::Gdi::{GetDC, ReleaseDC},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    },
    UI::{
        ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp},
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
            VK_F1,
        },
        WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY,
        },
    },
};

const HOTKEY_ID: i32 = 1;
const RUST_EXE: &str = "RustClient.exe";

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Settings {
    strength: f64,
    hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            strength: 1.5,
            hotkey: "F9".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
struct AppStatus {
    gamma_on: bool,
    rust_running: bool,
    strength: f64,
    hotkey: String,
}

struct AppState {
    settings: Settings,
    settings_path: PathBuf,
    gamma_on: bool,
    rust_running: bool,
    saved_ramp: [u16; 768],
    hotkey_tx: Sender<HotkeyCommand>,
}

enum HotkeyCommand {
    Set(String, Sender<Result<(), String>>),
    Stop,
}

#[derive(Clone)]
struct HotkeySpec {
    name: String,
    modifiers: u32,
    key_code: u32,
}

#[tauri::command]
fn get_status(state: State<'_, Arc<Mutex<AppState>>>) -> AppStatus {
    let state = state.lock().expect("state lock poisoned");
    state.status()
}

#[tauri::command]
fn toggle_gamma(state: State<'_, Arc<Mutex<AppState>>>) -> Result<AppStatus, String> {
    let mut state = state.lock().map_err(|_| "State lock failed".to_string())?;

    toggle_gamma_state(&mut state)?;

    Ok(state.status())
}

#[tauri::command]
fn set_strength(
    value: f64,
    state: State<'_, Arc<Mutex<AppState>>>,
) -> Result<AppStatus, String> {
    let mut state = state.lock().map_err(|_| "State lock failed".to_string())?;
    state.settings.strength = value.clamp(1.5, 2.0);

    if state.gamma_on {
        apply_gamma(state.settings.strength)?;
    }

    state.save_settings()?;
    Ok(state.status())
}

#[tauri::command]
fn set_hotkey(hotkey: String, state: State<'_, Arc<Mutex<AppState>>>) -> Result<AppStatus, String> {
    let mut state = state.lock().map_err(|_| "State lock failed".to_string())?;
    let hotkey = hotkey.trim().to_uppercase();

    if parse_hotkey(&hotkey).is_none() {
        return Err("Unsupported hotkey. Use F1-F24, A-Z, 0-9, or Ctrl/Alt/Shift combos.".into());
    }

    let (response_tx, response_rx) = mpsc::channel();
    state
        .hotkey_tx
        .send(HotkeyCommand::Set(hotkey.clone(), response_tx))
        .map_err(|_| "Hotkey worker is not available".to_string())?;
    response_rx
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| "Hotkey worker did not respond".to_string())??;

    state.settings.hotkey = hotkey;
    state.save_settings()?;
    Ok(state.status())
}

#[tauri::command]
fn minimize_window(window: WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|err| err.to_string())
}

#[tauri::command]
fn hide_window(window: WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|err| err.to_string())
}

#[tauri::command]
fn drag_window(window: WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|err| err.to_string())
}

impl AppState {
    fn status(&self) -> AppStatus {
        AppStatus {
            gamma_on: self.gamma_on,
            rust_running: self.rust_running,
            strength: self.settings.strength,
            hotkey: self.settings.hotkey.clone(),
        }
    }

    fn save_settings(&self) -> Result<(), String> {
        if let Some(parent) = self.settings_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }

        let json = serde_json::to_string_pretty(&self.settings).map_err(|err| err.to_string())?;
        fs::write(&self.settings_path, json).map_err(|err| err.to_string())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (hotkey_tx, hotkey_rx) = mpsc::channel();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let settings_path = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("settings.json");
            let settings = load_settings(&settings_path);
            let saved_ramp = read_current_gamma().unwrap_or_else(|_| identity_gamma());
            let app_state = Arc::new(Mutex::new(AppState {
                settings: settings.clone(),
                settings_path,
                gamma_on: false,
                rust_running: false,
                saved_ramp,
                hotkey_tx: hotkey_tx.clone(),
            }));

            app.manage(app_state.clone());
            spawn_hotkey_worker(settings.hotkey, hotkey_rx, app_state.clone());
            spawn_rust_check_worker(app_state.clone());
            build_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            toggle_gamma,
            set_strength,
            set_hotkey,
            minimize_window,
            hide_window,
            drag_window
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Toggle Gamma", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &toggle, &exit])?;
    let mut tray = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("SharpVision")
        .show_menu_on_left_click(true);

    if let Some(icon) = app.default_window_icon().cloned() {
        tray = tray.icon(icon);
    }

    tray
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => {
                open_main_window(app);
            }
            "toggle" => {
                let state_handle = app.state::<Arc<Mutex<AppState>>>();
                if let Ok(mut state) = state_handle.lock() {
                    let _ = toggle_gamma_state(&mut state);
                };
            }
            "exit" => {
                restore_before_exit(app);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                open_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

fn open_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn toggle_gamma_state(state: &mut AppState) -> Result<(), String> {
    state.gamma_on = !state.gamma_on;
    if state.gamma_on {
        apply_gamma(state.settings.strength)
    } else {
        restore_gamma(&state.saved_ramp)
    }
}

fn restore_before_exit(app: &tauri::AppHandle) {
    let state_handle = app.state::<Arc<Mutex<AppState>>>();
    if let Ok(mut state) = state_handle.lock() {
        if state.gamma_on {
            let _ = restore_gamma(&state.saved_ramp);
            state.gamma_on = false;
        }
        let _ = state.hotkey_tx.send(HotkeyCommand::Stop);
        let _ = state.save_settings();
    };
}

fn load_settings(path: &PathBuf) -> Settings {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
        .map(|settings| Settings {
            strength: settings.strength.clamp(1.5, 2.0),
            hotkey: settings.hotkey.trim().to_uppercase(),
        })
        .filter(|settings| parse_hotkey(&settings.hotkey).is_some())
        .unwrap_or_default()
}

fn spawn_rust_check_worker(state: Arc<Mutex<AppState>>) {
    thread::spawn(move || loop {
        let rust_running = process_exists(RUST_EXE);
        let rust_active = foreground_process_matches(RUST_EXE);

        if let Ok(mut state) = state.lock() {
            state.rust_running = rust_running;
            if rust_active && state.gamma_on {
                let _ = apply_gamma(state.settings.strength);
            }
        }

        thread::sleep(Duration::from_secs(1));
    });
}

fn spawn_hotkey_worker(
    initial_hotkey: String,
    rx: mpsc::Receiver<HotkeyCommand>,
    state: Arc<Mutex<AppState>>,
) {
    thread::spawn(move || {
        let mut registered = register_hotkey(&initial_hotkey)
            .ok()
            .map(|_| initial_hotkey);

        loop {
            let mut msg = unsafe { std::mem::zeroed::<MSG>() };
            unsafe {
                while PeekMessageW(&mut msg, null_hwnd(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_HOTKEY {
                        toggle_gamma_from_worker(&state);
                    }
                }
            }

            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(HotkeyCommand::Set(hotkey, response_tx)) => {
                    let previous = registered.take();
                    if previous.is_some() {
                        unsafe {
                            UnregisterHotKey(null_hwnd(), HOTKEY_ID);
                        }
                    }
                    let result = register_hotkey(&hotkey);
                    match result {
                        Ok(()) => {
                            registered = Some(hotkey);
                            let _ = response_tx.send(Ok(()));
                        }
                        Err(err) => {
                            if let Some(previous_hotkey) = previous {
                                if register_hotkey(&previous_hotkey).is_ok() {
                                    registered = Some(previous_hotkey);
                                }
                            }
                            let _ = response_tx.send(Err(err));
                        }
                    }
                }
                Ok(HotkeyCommand::Stop) => {
                    if registered.is_some() {
                        unsafe {
                            UnregisterHotKey(null_hwnd(), HOTKEY_ID);
                        }
                    }
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            thread::sleep(Duration::from_millis(10));
        }
    });
}

fn toggle_gamma_from_worker(state: &Arc<Mutex<AppState>>) {
    if let Ok(mut state) = state.lock() {
        state.gamma_on = !state.gamma_on;
        let _ = if state.gamma_on {
            apply_gamma(state.settings.strength)
        } else {
            restore_gamma(&state.saved_ramp)
        };
    }
}

fn register_hotkey(hotkey: &str) -> Result<(), String> {
    let spec = parse_hotkey(hotkey).ok_or_else(|| "Unsupported hotkey".to_string())?;
    let ok = unsafe {
        RegisterHotKey(
            null_hwnd(),
            HOTKEY_ID,
            spec.modifiers | MOD_NOREPEAT,
            spec.key_code,
        )
    };

    if ok == 0 {
        Err(format!("Could not register {}", spec.name))
    } else {
        Ok(())
    }
}

fn parse_hotkey(value: &str) -> Option<HotkeySpec> {
    let parts = value
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let key = *parts.last()?;
    let mut modifiers = 0;

    for modifier in &parts[..parts.len().saturating_sub(1)] {
        match *modifier {
            "CTRL" | "CONTROL" => modifiers |= MOD_CONTROL,
            "ALT" => modifiers |= MOD_ALT,
            "SHIFT" => modifiers |= MOD_SHIFT,
            _ => return None,
        }
    }

    let key_code = if let Some(number) = key.strip_prefix('F') {
        let index = number.parse::<u32>().ok()?;
        if !(1..=24).contains(&index) {
            return None;
        }
        VK_F1 as u32 + index - 1
    } else if key.len() == 1 {
        let ch = key.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            ch as u32
        } else {
            return None;
        }
    } else {
        return None;
    };

    Some(HotkeySpec {
        name: value.to_string(),
        modifiers,
        key_code,
    })
}

fn apply_gamma(strength: f64) -> Result<(), String> {
    let strength = strength.clamp(1.5, 2.0);
    let mut ramp = [0u16; 768];

    for index in 0..256 {
        let value = ((index as f64) * strength * 256.0).min(65535.0) as u16;
        ramp[index] = value;
        ramp[256 + index] = value;
        ramp[512 + index] = value;
    }

    set_gamma(&ramp)
}

fn restore_gamma(saved_ramp: &[u16; 768]) -> Result<(), String> {
    set_gamma(saved_ramp)
}

fn read_current_gamma() -> Result<[u16; 768], String> {
    let mut ramp = [0u16; 768];
    let hdc = unsafe { GetDC(null_hwnd()) };
    if hdc == null_hwnd() {
        return Err("Could not access display context".into());
    }

    let ok = unsafe { GetDeviceGammaRamp(hdc, ramp.as_mut_ptr().cast()) };
    unsafe {
        ReleaseDC(null_hwnd(), hdc);
    }

    if ok == 0 {
        Err("Could not read current gamma ramp".into())
    } else {
        Ok(ramp)
    }
}

fn set_gamma(ramp: &[u16; 768]) -> Result<(), String> {
    let hdc = unsafe { GetDC(null_hwnd()) };
    if hdc == null_hwnd() {
        return Err("Could not access display context".into());
    }

    let ok = unsafe { SetDeviceGammaRamp(hdc, ramp.as_ptr().cast()) };
    unsafe {
        ReleaseDC(null_hwnd(), hdc);
    }

    if ok == 0 {
        Err("Could not set gamma ramp".into())
    } else {
        Ok(())
    }
}

fn identity_gamma() -> [u16; 768] {
    let mut ramp = [0u16; 768];
    for index in 0..256 {
        let value = (index * 257) as u16;
        ramp[index] = value;
        ramp[256 + index] = value;
        ramp[512 + index] = value;
    }
    ramp
}

fn process_exists(name: &str) -> bool {
    process_id_by_name(name).is_some()
}

fn foreground_process_matches(name: &str) -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd == null_hwnd() {
        return false;
    }

    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }

    if pid == 0 {
        return false;
    }

    process_name_by_pid(pid)
        .map(|process_name| process_name.eq_ignore_ascii_case(name))
        .unwrap_or(false)
}

fn process_id_by_name(name: &str) -> Option<u32> {
    visit_processes(|entry_name, pid| entry_name.eq_ignore_ascii_case(name).then_some(pid))
}

fn process_name_by_pid(target_pid: u32) -> Option<String> {
    visit_processes(|entry_name, pid| (pid == target_pid).then_some(entry_name))
}

fn visit_processes<T>(mut f: impl FnMut(String, u32) -> Option<T>) -> Option<T> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }

    let mut entry = unsafe { std::mem::zeroed::<PROCESSENTRY32W>() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while has_entry {
        let name = wide_process_name(&entry.szExeFile);
        if let Some(result) = f(name, entry.th32ProcessID) {
            unsafe {
                CloseHandle(snapshot);
            }
            return Some(result);
        }
        has_entry = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }

    unsafe {
        CloseHandle(snapshot);
    }
    None
}

fn wide_process_name(value: &[u16]) -> String {
    let end = value.iter().position(|ch| *ch == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..end])
}

fn null_hwnd() -> HWND {
    std::ptr::null_mut()
}

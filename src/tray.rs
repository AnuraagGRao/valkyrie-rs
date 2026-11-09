//! Windows System Tray Integration & Background Management (Kei OS)
//!
//! Provides native Windows system tray icon and context menu:
//! - Left click: Brings Cyber Dashboard window to the front
//! - Right click menu: Open Dashboard, Save Clip Now (Instant Replay), Open Clips Folder, Exit
//! - Sleek non-intrusive sound playback (replaces Windows error bongs)
//! - Clean win32 message pump thread with zero CPU overhead

use std::mem;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use colored::*;
use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::RwLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn OpenWindowStationA(lpszWinSta: *const u8, fInherit: i32, dwDesiredAccess: u32) -> isize;
    fn SetProcessWindowStation(hWinSta: isize) -> i32;
    fn OpenDesktopA(lpszDesktop: *const u8, dwFlags: u32, fInherit: i32, dwDesiredAccess: u32) -> isize;
    fn SetThreadDesktop(hDesktop: isize) -> i32;
    fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> HWND;
    fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> i32;
    fn SetForegroundWindow(hWnd: HWND) -> i32;
    fn BringWindowToTop(hWnd: HWND) -> i32;
}

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(pszSound: *const u16, hmod: isize, fdwSound: u32) -> i32;
}

const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

pub const DASHBOARD_TITLE: &str = "VALKYRIE // SHADOWPLAY ENGINE";
const WM_TRAYICON: u32 = WM_USER + 101;

const IDM_TITLE: usize = 1000;
const IDM_DASHBOARD: usize = 1001;
const IDM_SAVE_CLIP: usize = 1002;
const IDM_OPEN_FOLDER: usize = 1003;
const IDM_EXIT: usize = 1004;

/// Plays a smooth non-intrusive Windows notification chime (replacing Windows error sounds)
pub fn play_cyber_sound() {
    let sound_path: Vec<u16> = "C:\\Windows\\Media\\Windows Notify Messaging.wav\0"
        .encode_utf16()
        .collect();
    unsafe {
        // SND_FILENAME = 0x00020000, SND_ASYNC = 0x0001
        PlaySoundW(sound_path.as_ptr(), 0, 0x00020001);
    }
}

pub enum UiSignal {
    ShowDashboard,
    Exit,
}

#[derive(Clone)]
pub enum TrayNotification {
    Balloon { title: String, message: String },
}

#[derive(Clone)]
pub struct TrayNotifier {
    tx: Sender<TrayNotification>,
}

impl TrayNotifier {
    pub fn show_balloon(&self, title: &str, message: &str) {
        let _ = self.tx.send(TrayNotification::Balloon {
            title: title.to_string(),
            message: message.to_string(),
        });
    }
}

pub struct SystemTray {
    pub output_dir: Arc<RwLock<PathBuf>>,
    pub ui_tx: Sender<UiSignal>,
    pub running: Arc<AtomicBool>,
    pub trigger_manual_save: Arc<AtomicBool>,
    notify_rx: Receiver<TrayNotification>,
}

impl SystemTray {
    pub fn new(
        output_dir: Arc<RwLock<PathBuf>>,
        ui_tx: Sender<UiSignal>,
        running: Arc<AtomicBool>,
        trigger_manual_save: Arc<AtomicBool>,
    ) -> (Self, TrayNotifier) {
        let (notify_tx, notify_rx) = unbounded();
        let tray = Self {
            output_dir,
            ui_tx,
            running,
            trigger_manual_save,
            notify_rx,
        };
        let notifier = TrayNotifier { tx: notify_tx };
        (tray, notifier)
    }

    pub fn spawn_in_background(self) -> thread::JoinHandle<()> {
        thread::Builder::new()
            .name("valkyrie-tray".to_string())
            .spawn(move || {
                if let Err(e) = self.run_event_loop() {
                    eprintln!("System tray error: {:?}", e);
                }
            })
            .expect("Failed to spawn tray thread")
    }

    fn run_event_loop(self) -> anyhow::Result<()> {
        unsafe {
            // Attach to interactive desktop so system tray is visible to Radi
            let hwinsta = OpenWindowStationA(b"WinSta0\0".as_ptr(), 0, 0x37F);
            if hwinsta != 0 {
                SetProcessWindowStation(hwinsta);
                let hdesk = OpenDesktopA(b"Default\0".as_ptr(), 0, 0, 0x1FF);
                if hdesk != 0 {
                    SetThreadDesktop(hdesk);
                }
            }

            let class_name = to_wide_chars("ValkyrieTrayWindowClass");
            let hinstance = GetModuleHandleW(ptr::null());

            let wnd_class = WNDCLASSEXW {
                cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance as *mut _,
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: ptr::null_mut(),
            };

            RegisterClassExW(&wnd_class);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                to_wide_chars("ValkyrieTrayWindow").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                hinstance as *mut _,
                ptr::null_mut(),
            );

            if hwnd.is_null() {
                anyhow::bail!("Failed to create message-only window for system tray");
            }

            // Store tray instance pointer in HWND user data
            let tray_ptr = &self as *const SystemTray as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, tray_ptr);

            // Load custom Valkyrie icon from assets or executable directory
            let hicon = load_valkyrie_icon();

            let mut nid: NOTIFYICONDATAW = mem::zeroed();
            nid.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 100;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAYICON;
            nid.hIcon = hicon;

            let tip = "Valkyrie // Autonomous ShadowPlay Engine (Active)";
            copy_to_wide_array(tip, &mut nid.szTip);

            let add_res = Shell_NotifyIconW(NIM_ADD, &nid);
            if add_res != 0 {
                println!("{} {}", "✔".green(), "Valkyrie icon registered in Windows System Tray!".bright_green().bold());
            }

            // Message pump with non-blocking peek to process incoming balloon notifications
            let mut msg: MSG = mem::zeroed();
            while self.running.load(Ordering::Relaxed) {
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        self.running.store(false, Ordering::Relaxed);
                        let _ = self.ui_tx.send(UiSignal::Exit);
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                // Check for incoming balloon notifications from capture loop
                while let Ok(notif) = self.notify_rx.try_recv() {
                    match notif {
                        TrayNotification::Balloon { title, message } => {
                            let mut balloon_nid: NOTIFYICONDATAW = mem::zeroed();
                            balloon_nid.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
                            balloon_nid.hWnd = hwnd;
                            balloon_nid.uID = 100;
                            balloon_nid.uFlags = NIF_INFO;
                            balloon_nid.dwInfoFlags = 1; // NIIF_INFO
                            copy_to_wide_array(&title, &mut balloon_nid.szInfoTitle);
                            copy_to_wide_array(&message, &mut balloon_nid.szInfo);
                            Shell_NotifyIconW(NIM_MODIFY, &balloon_nid);
                        }
                    }
                }

                thread::sleep(std::time::Duration::from_millis(30));
            }

            // Cleanup tray icon on exit
            Shell_NotifyIconW(NIM_DELETE, &nid);
            if !hicon.is_null() {
                DestroyIcon(hicon);
            }
            DestroyWindow(hwnd);
        }

        Ok(())
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let event = (lparam & 0xFFFF) as u32;
            let ptr_val = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if ptr_val != 0 {
                let tray = &*(ptr_val as *const SystemTray);
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        println!("\n🖥 [TRAY] Left click: Restoring Valkyrie Dashboard...");
                        show_dashboard_window();
                        let _ = tray.ui_tx.send(UiSignal::ShowDashboard);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        handle_tray_menu(hwnd, tray);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn show_dashboard_window() {
    let title = to_wide_chars(DASHBOARD_TITLE);
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            println!("  ✔ Found Dashboard HWND: {:?}. Bringing to front...", hwnd);
            ShowWindow(hwnd, SW_RESTORE);
            ShowWindow(hwnd, SW_SHOW);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
        } else {
            println!("  ℹ Dashboard window not found by FindWindowW (might be initializing).");
        }
    }
}

unsafe fn handle_tray_menu(hwnd: HWND, tray: &SystemTray) {
    let mut cursor_pos: POINT = mem::zeroed();
    GetCursorPos(&mut cursor_pos);

    let hmenu = CreatePopupMenu();
    if hmenu.is_null() {
        return;
    }

    let title_text = to_wide_chars("⚡ VALKYRIE // SHADOWPLAY ENGINE");
    AppendMenuW(hmenu, MF_STRING | MF_GRAYED | MF_DISABLED, IDM_TITLE, title_text.as_ptr());
    AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());

    let dash_text = to_wide_chars("🖥 Open Dashboard");
    AppendMenuW(hmenu, MF_STRING, IDM_DASHBOARD, dash_text.as_ptr());

    let save_text = to_wide_chars("🎬 Save Clip Now (Instant Replay)");
    AppendMenuW(hmenu, MF_STRING, IDM_SAVE_CLIP, save_text.as_ptr());

    let current_dir = tray.output_dir.read().clone();
    let folder_name = current_dir.file_name().and_then(|n| n.to_str()).unwrap_or("Clips");
    let open_text = to_wide_chars(format!("📁 Open Clips Folder ({})", folder_name).as_str());
    AppendMenuW(hmenu, MF_STRING, IDM_OPEN_FOLDER, open_text.as_ptr());

    AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());

    let exit_text = to_wide_chars("❌ Exit Valkyrie");
    AppendMenuW(hmenu, MF_STRING, IDM_EXIT, exit_text.as_ptr());

    SetForegroundWindow(hwnd);

    let cmd = TrackPopupMenu(
        hmenu,
        TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | 0x0100,
        cursor_pos.x,
        cursor_pos.y,
        0,
        hwnd,
        ptr::null(),
    );

    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(hmenu);

    match cmd as usize {
        IDM_DASHBOARD => {
            println!("\n🖥 [TRAY] Menu: Opening Valkyrie Dashboard...");
            show_dashboard_window();
            let _ = tray.ui_tx.send(UiSignal::ShowDashboard);
        }
        IDM_SAVE_CLIP => {
            println!("\n⚡ [TRAY] Menu: Manual Instant Replay requested by user!");
            play_cyber_sound();
            tray.trigger_manual_save.store(true, Ordering::SeqCst);
        }
        IDM_OPEN_FOLDER => {
            let dir = tray.output_dir.read().clone();
            println!("\n📁 [TRAY] Menu: Opening clips directory: {}", dir.display());
            play_cyber_sound();
            open_clips_directory(&dir);
        }
        IDM_EXIT => {
            println!("\n⚡ [TRAY] Menu: Exit requested by user. Shutting down cleanly...");
            tray.running.store(false, Ordering::SeqCst);
            let _ = tray.ui_tx.send(UiSignal::Exit);
            PostQuitMessage(0);
        }
        _ => {}
    }
}

pub fn open_clips_directory(dir: &Path) {
    let p = dir.to_path_buf();
    thread::spawn(move || {
        let _ = std::process::Command::new("explorer.exe")
            .arg(&p)
            .spawn();
    });
}

fn load_valkyrie_icon() -> HICON {
    let candidates = [
        PathBuf::from("assets/valkyrie.ico"),
        PathBuf::from("../assets/valkyrie.ico"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("assets/valkyrie.ico")))
            .unwrap_or_else(|| PathBuf::from("assets/valkyrie.ico")),
    ];

    for path in &candidates {
        if path.exists() {
            if let Ok(canon) = path.canonicalize() {
                let wide_path = to_wide_chars(canon.to_str().unwrap_or(""));
                unsafe {
                    let hicon = LoadImageW(
                        ptr::null_mut(),
                        wide_path.as_ptr(),
                        IMAGE_ICON,
                        32,
                        32,
                        LR_LOADFROMFILE | LR_DEFAULTSIZE,
                    ) as HICON;
                    if !hicon.is_null() {
                        return hicon;
                    }
                }
            }
        }
    }

    unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
}

fn to_wide_chars(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_to_wide_array(src: &str, dest: &mut [u16]) {
    let wide = src.encode_utf16().collect::<Vec<u16>>();
    let copy_len = wide.len().min(dest.len() - 1);
    dest[..copy_len].copy_from_slice(&wide[..copy_len]);
    dest[copy_len] = 0;
}

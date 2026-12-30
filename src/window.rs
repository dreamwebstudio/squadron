//! Squadron's own window, on Windows only: the web view that is part of Windows, in a frame without a title bar.
//! The page draws the top bar, and window.js adds the three buttons and says when the bar is dragged.
//! It runs as a second, short process of Squadron, so closing the window gives all its memory back.
//! Without the web view, or with SQUADRON_BROWSER set, Squadron opens in a browser window as it does elsewhere.

use crate::{desktop, setup};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::PathBuf;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Holds the address for the process that shows the window. Other people on this PC cannot read it there.
pub const ASKED: &str = "SQUADRON_WINDOW";
const SCRIPT: &str = include_str!("window.js");
/// The strip above the page that resizes the window. It has the color of the top bar, so nobody sees it.
const EDGE: i32 = 4;
const ALIVE: &str = r#"(async url => { try { if (typeof TOKEN === "string" && !retired && (await fetch("/api/key", { headers: { "X-Squadron": TOKEN } })).ok) return; } catch {} location.replace(url); })"#;

struct View {
    controller: ICoreWebView2Controller,
    page: ICoreWebView2,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static HOME: RefCell<String> = const { RefCell::new(String::new()) };
}

fn view<T>(what: impl FnOnce(&View) -> T) -> Option<T> {
    // Cloned first: some calls come straight back into the window.
    let view = VIEW.with(|v| v.borrow().as_ref().map(|v| View { controller: v.controller.clone(), page: v.page.clone() }))?;
    Some(what(&view))
}

/// A test copy with a port of its own also has a window of its own.
fn class() -> HSTRING {
    format!("SquadronWindow{}", std::env::var("SQUADRON_PORT").unwrap_or_default()).into()
}

fn ours(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:") && !url.contains(['"', '\\', '<'])
}

/// Shows the window that is open already, or starts one. False: there is no web view on this PC.
pub fn show(url: &str) -> bool {
    if std::env::var_os("SQUADRON_BROWSER").is_some() {
        return false;
    }
    unsafe {
        if let Ok(open) = FindWindowW(&class(), PCWSTR::null()) {
            let mut process = 0;
            GetWindowThreadProcessId(open, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
            let data = COPYDATASTRUCT { dwData: 1, cbData: url.len() as u32, lpData: url.as_ptr() as *mut _ };
            let mut answer = 0;
            SendMessageTimeoutW(open, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 3000, Some(&mut answer));
            if answer == 1 {
                return true;
            }
        }
        let mut version = PWSTR::null();
        if GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version).is_err() || version.is_null() {
            return false;
        }
        CoTaskMemFree(Some(version.0 as *const _));
    }
    std::env::current_exe().is_ok_and(|me| std::process::Command::new(me).env(ASKED, url).spawn().is_ok())
}

/// The second process: shows the window until it is closed.
pub fn run(url: &str) {
    if ours(url) && unsafe { open(url) }.is_err() {
        desktop::browse(url);
    }
}

/// What the web view keeps for itself, such as its cache.
pub fn folder() -> Option<PathBuf> {
    match desktop::folder_from("SQUADRON_DIR") {
        Some(chosen) => Some(chosen.join("window")),
        None => desktop::folder_from("LOCALAPPDATA").map(|p| p.join(r"Squadron\window")),
    }
}

unsafe fn open(url: &str) -> Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    HOME.with(|h| *h.borrow_mut() = url.split("/?").next().unwrap_or(url).to_string() + "/");
    let module = HINSTANCE(GetModuleHandleW(None)?.0);
    let name = class();
    let icon = |size| LoadImageW(Some(module), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(size), GetSystemMetrics(size), LR_SHARED).map(|i| HICON(i.0)).unwrap_or_default();
    let look = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(handle),
        hInstance: module,
        lpszClassName: PCWSTR(name.as_ptr()),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hbrBackground: CreateSolidBrush(COLORREF(0x29_24_21)),
        hIcon: icon(SM_CXICON),
        hIconSm: icon(SM_CXSMICON),
        ..Default::default()
    };
    RegisterClassExW(&look);
    let window = CreateWindowExW(WINDOW_EX_STYLE(0), &name, w!("Squadron"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, None, None, Some(module), None)?;
    let dark = BOOL(1);
    let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
    let border = COLORREF(0x3a_33_2f);
    let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
    place(window);

    let folder = folder().ok_or(E_FAIL)?;
    let _ = std::fs::create_dir_all(&folder);
    let folder = HSTRING::from(folder.as_os_str());
    let (start, again) = (url.to_string(), url.to_string());
    let ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |done, environment| {
        let made = done.and_then(|_| {
            let start = start.clone();
            environment.ok_or(E_FAIL)?.CreateCoreWebView2Controller(
                window,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |done, controller| {
                    if done.and_then(|_| fill(window, controller.ok_or(E_FAIL)?, &start)).is_err() {
                        instead(window, &start);
                    }
                    Ok(())
                })),
            )
        });
        if made.is_err() {
            instead(window, &again);
        }
        Ok(())
    }));
    CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, None, &ready).inspect_err(|_| drop(DestroyWindow(window)))?;

    let mut message = MSG::default();
    while GetMessageW(&mut message, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    Ok(())
}

/// The web view did not start after all.
fn instead(window: HWND, url: &str) {
    desktop::browse(url);
    let _ = unsafe { DestroyWindow(window) };
}

unsafe fn fill(window: HWND, controller: ICoreWebView2Controller, url: &str) -> Result<()> {
    if let Ok(second) = controller.cast::<ICoreWebView2Controller2>() {
        let _ = second.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 8, G: 9, B: 11 });
    }
    let page = controller.CoreWebView2()?;
    let settings = page.Settings()?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetIsStatusBarEnabled(false)?;
    page.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SCRIPT), &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))))?;

    let mut token = 0;
    page.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, event| {
            let mut text = PWSTR::null();
            if event.ok_or(E_FAIL)?.TryGetWebMessageAsString(&mut text).is_ok() {
                asked(window, &take_pwstr(text));
            }
            Ok(())
        })),
        &mut token,
    )?;
    page.add_DocumentTitleChanged(
        &DocumentTitleChangedEventHandler::create(Box::new(move |page, _| {
            let mut title = PWSTR::null();
            page.ok_or(E_FAIL)?.DocumentTitle(&mut title)?;
            SetWindowTextW(window, &HSTRING::from(take_pwstr(title)))
        })),
        &mut token,
    )?;
    page.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))
        })),
        &mut token,
    )?;
    // Only Squadron's own page is shown here. Anything else opens in the person's browser.
    page.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, event| {
            let event = event.ok_or(E_FAIL)?;
            let mut url = PWSTR::null();
            event.Uri(&mut url)?;
            let url = take_pwstr(url);
            if !HOME.with(|h| url.starts_with(h.borrow().as_str())) {
                event.SetCancel(true)?;
                outside(&url);
            }
            Ok(())
        })),
        &mut token,
    )?;
    page.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, event| {
            let event = event.ok_or(E_FAIL)?;
            event.SetHandled(true)?;
            let mut url = PWSTR::null();
            event.Uri(&mut url)?;
            outside(&take_pwstr(url));
            Ok(())
        })),
        &mut token,
    )?;
    page.add_ProcessFailed(
        &ProcessFailedEventHandler::create(Box::new(move |page, event| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            event.ok_or(E_FAIL)?.ProcessFailedKind(&mut kind)?;
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)),
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => page.ok_or(E_FAIL)?.Reload(),
                _ => Ok(()),
            }
        })),
        &mut token,
    )?;

    VIEW.with(|v| *v.borrow_mut() = Some(View { controller: controller.clone(), page: page.clone() }));
    fit(window);
    page.Navigate(&HSTRING::from(url))?;
    let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    Ok(())
}

fn outside(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        desktop::hand_over(url.as_ref()).ok();
    }
}

/// What the page asks of its window. These few words are all it can say.
unsafe fn asked(window: HWND, word: &str) {
    let _ = match word {
        "min" => ShowWindow(window, SW_MINIMIZE).ok(),
        "max" => ShowWindow(window, if IsZoomed(window).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }).ok(),
        "close" => PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)),
        // Windows moves it from here on, with everything that belongs to it, such as sticking to the edges.
        "drag" => {
            let _ = ReleaseCapture();
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            PostMessageW(Some(window), WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), spot(at))
        }
        "menu" => menu(window),
        "ready" => tell(window),
        word => match word.strip_prefix("color ").and_then(|c| u32::from_str_radix(c, 16).ok()) {
            Some(c) => {
                let brush = CreateSolidBrush(COLORREF((c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff));
                let old = SetClassLongPtrW(window, GCLP_HBRBACKGROUND, brush.0 as isize);
                let _ = DeleteObject(HGDIOBJ(old as _));
                InvalidateRect(Some(window), None, true).ok()
            }
            None => Ok(()),
        },
    };
}

fn spot(at: POINT) -> LPARAM {
    LPARAM(((at.y as u32 & 0xffff) << 16 | at.x as u32 & 0xffff) as i32 as isize)
}

/// The menu that a right click on a title bar opens.
unsafe fn menu(window: HWND) -> Result<()> {
    let menu = GetSystemMenu(window, false);
    let big = IsZoomed(window).as_bool();
    let on = |yes: bool| if yes { MF_ENABLED } else { MF_GRAYED };
    for (item, yes) in [(SC_RESTORE, big), (SC_MAXIMIZE, !big), (SC_SIZE, !big), (SC_MOVE, !big), (SC_MINIMIZE, true), (SC_CLOSE, true)] {
        let _ = EnableMenuItem(menu, item, MF_BYCOMMAND | on(yes));
    }
    let mut at = POINT::default();
    GetCursorPos(&mut at)?;
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
    if chosen.0 != 0 {
        PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(chosen.0 as usize), LPARAM(0))?;
    }
    Ok(())
}

/// Tells the page whether the window fills the screen, for the picture on its middle button.
unsafe fn tell(window: HWND) -> Result<()> {
    let word = if IsZoomed(window).as_bool() { w!("full") } else { w!("normal") };
    view(|v| v.page.PostWebMessageAsString(word)).unwrap_or(Ok(()))
}

unsafe fn scaled(window: HWND, size: i32) -> i32 {
    size * GetDpiForWindow(window) as i32 / 96
}

unsafe fn fit(window: HWND) {
    let small = IsIconic(window).as_bool();
    let mut area = RECT::default();
    let _ = GetClientRect(window, &mut area);
    if !IsZoomed(window).as_bool() {
        area.top = scaled(window, EDGE);
    }
    view(|v| {
        // A window in the taskbar rests, just like a hidden tab.
        let _ = v.controller.SetIsVisible(!small);
        if !small {
            let _ = v.controller.SetBounds(area);
        }
    });
}

/// Where the window was last time, or the middle of the screen.
fn note() -> PathBuf {
    setup::folder().join("window.json")
}

unsafe fn place(window: HWND) {
    let kept: Value = std::fs::read_to_string(note()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let side = |name: &str| kept[name].as_i64().map(|n| n.clamp(-32000, 32000) as i32);
    if let (Some(left), Some(top), Some(right), Some(bottom)) = (side("left"), side("top"), side("right"), side("bottom")) {
        let rect = RECT { left, top, right, bottom };
        // A screen that is gone would leave the window out of sight.
        if right - left > 200 && bottom - top > 200 && !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid() {
            let show = if kept["full"] == true { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL };
            let how = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, showCmd: show.0 as u32, rcNormalPosition: rect, ..Default::default() };
            if SetWindowPlacement(window, &how).is_ok() {
                return;
            }
        }
    }
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY), &mut screen);
    let area = screen.rcWork;
    let (wide, high) = (area.right - area.left, area.bottom - area.top);
    let (w, h) = (scaled(window, 1600).min(wide * 92 / 100), scaled(window, 960).min(high * 92 / 100));
    let _ = SetWindowPos(window, None, area.left + (wide - w) / 2, area.top + (high - h) / 2, w, h, SWP_NOZORDER | SWP_FRAMECHANGED);
    let _ = ShowWindow(window, SW_SHOWNORMAL);
}

unsafe fn remember(window: HWND) {
    let mut how = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if GetWindowPlacement(window, &mut how).is_ok() {
        let r = how.rcNormalPosition;
        let full = IsZoomed(window).as_bool() || how.flags.contains(WPF_RESTORETOMAXIMIZED) && IsIconic(window).as_bool();
        let _ = std::fs::write(note(), json!({ "left": r.left, "top": r.top, "right": r.right, "bottom": r.bottom, "full": full }).to_string());
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        // Takes the title bar away and leaves the invisible edges at the other three sides, so resizing and the shadow stay.
        WM_NCCALCSIZE if w.0 != 0 => {
            let rect = l.0 as *mut RECT;
            let top = (*rect).top;
            let answer = DefWindowProcW(window, message, w, l);
            (*rect).top = top;
            if IsZoomed(window).as_bool() {
                let dpi = GetDpiForWindow(window);
                // A window that fills the screen sticks out by its edge.
                (*rect).top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            }
            return answer;
        }
        WM_NCHITTEST => {
            let mut at = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            let _ = ScreenToClient(window, &mut at);
            let mut area = RECT::default();
            let _ = GetClientRect(window, &mut area);
            if !IsZoomed(window).as_bool() && (0..scaled(window, EDGE)).contains(&at.y) && (0..area.right).contains(&at.x) {
                let corner = scaled(window, 12);
                return LRESULT(if at.x < corner { HTTOPLEFT } else if at.x >= area.right - corner { HTTOPRIGHT } else { HTTOP } as isize);
            }
        }
        WM_SIZE => {
            fit(window);
            let _ = tell(window);
            return LRESULT(0);
        }
        WM_MOVE | WM_MOVING => {
            view(|v| v.controller.NotifyParentWindowPositionChanged());
        }
        WM_EXITSIZEMOVE => remember(window),
        WM_SETFOCUS => {
            view(|v| v.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC));
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            let limits = l.0 as *mut MINMAXINFO;
            (*limits).ptMinTrackSize = POINT { x: scaled(window, 480), y: scaled(window, 480) };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        // Squadron was opened again: this window comes forward, and moves to the new start if its own has ended.
        WM_COPYDATA => {
            let data = &*(l.0 as *const COPYDATASTRUCT);
            if data.dwData != 1 || data.lpData.is_null() || data.cbData > 300 {
                return LRESULT(0);
            }
            let url = String::from_utf8_lossy(std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize)).into_owned();
            if !ours(&url) {
                return LRESULT(0);
            }
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
            HOME.with(|h| *h.borrow_mut() = url.split("/?").next().unwrap_or(&url).to_string() + "/");
            view(|v| v.page.ExecuteScript(&HSTRING::from(format!("{ALIVE}(\"{url}\")")), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())))));
            return LRESULT(1);
        }
        WM_CLOSE => {
            remember(window);
            view(|v| v.controller.Close());
            VIEW.with(|v| *v.borrow_mut() = None);
            let _ = DestroyWindow(window);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(window, message, w, l)
}

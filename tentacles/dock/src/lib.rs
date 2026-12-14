//! Dock tentacle: replaces the Windows taskbar with a dock at the bottom of every monitor.

mod actions;
mod apps;
mod icons;
mod render;
mod taskbar;

use std::cell::RefCell;

use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetMonitorInfoW, HDC,
    HGDIOBJ, HMONITOR, MONITORINFO, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

use apps::AppGroup;
use icons::IconCache;
use render::Metrics;
use taskbar::NativeTaskbar;

const CLASS: &str = "KrakenDock";
const TIMER_REFRESH: usize = 1;
const REFRESH_MS: u32 = 250;

// Menu command ids.
const CMD_CLOSE: usize = 10;
const CMD_KILL: usize = 11;
const CMD_ADMIN: usize = 12;
const CMD_LOCATION: usize = 13;
const CMD_PIN: usize = 14;
const CMD_TASKMGR: usize = 20;
const CMD_SETTINGS: usize = 21;
const CMD_QUIT: usize = 22;

/// One dock window, bound to one monitor.
struct DockWin {
    hwnd: HWND,
    monitor: HMONITOR,
    metrics: Metrics,
    groups: Vec<AppGroup>,
    /// Order of the apps as shown (exe paths), kept stable while apps come and go.
    order: Vec<String>,
    hover: Option<usize>,
    tracking: bool,
    shown: bool,
}

struct State {
    docks: Vec<DockWin>,
    icons: IconCache,
    taskbar: NativeTaskbar,
    taskbar_created: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub struct Dock;

impl Dock {
    pub fn new() -> Self {
        Dock
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

impl Tentacle for Dock {
    fn name(&self) -> &'static str {
        "dock"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        register_class()?;
        let taskbar_created = unsafe { RegisterWindowMessageW(WideStr::new("TaskbarCreated").pcwstr()) };
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                docks: Vec::new(),
                icons: IconCache::default(),
                taskbar: NativeTaskbar::new(),
                taskbar_created,
            })
        });
        rebuild_docks();
        with_state(|st| st.taskbar.hide());
        info!("dock ligada");
        Ok(())
    }

    fn disable(&mut self) {
        let docks: Vec<HWND> = with_state(|st| {
            st.taskbar.restore();
            st.docks.drain(..).map(|d| d.hwnd).collect()
        })
        .unwrap_or_default();
        for h in docks {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
        STATE.with(|s| *s.borrow_mut() = None);
        info!("dock desligada, barra do Windows de volta");
    }
}

/// Emergency path for the head's panic hook: brings the native taskbar back.
pub fn restore_native_taskbar() {
    NativeTaskbar::new().restore();
}

/// Used by `kraken --sair`: tells the running kraken to close cleanly.
pub fn ask_running_to_quit() {
    unsafe {
        if let Ok(h) = FindWindowW(WideStr::new(CLASS).pcwstr(), None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn register_class() -> windows::core::Result<()> {
    let name = WideStr::new(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(None)? }.into(),
        lpszClassName: name.pcwstr(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
    Ok(())
}

/// Creates one dock per monitor, destroying the old ones (monitors or DPI changed).
fn rebuild_docks() {
    let old: Vec<HWND> = with_state(|st| st.docks.drain(..).map(|d| d.hwnd).collect()).unwrap_or_default();
    for h in old {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HMONITOR>)).push(m) };
        BOOL(1)
    }
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut monitors as *mut _ as isize));
    }
    let class = WideStr::new(CLASS);
    let mut first: Option<HWND> = None;
    for monitor in monitors {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class.pcwstr(),
                WideStr::new("kraken dock").pcwstr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { continue };
        first.get_or_insert(hwnd);
        let metrics = Metrics::for_scale(scale_of(monitor));
        with_state(|st| {
            st.docks.push(DockWin {
                hwnd,
                monitor,
                metrics,
                groups: Vec::new(),
                order: Vec::new(),
                hover: None,
                tracking: false,
                shown: false,
            })
        });
    }
    if let Some(h) = first {
        unsafe { SetTimer(Some(h), TIMER_REFRESH, REFRESH_MS, None) };
    }
    refresh_all(true);
}

fn scale_of(monitor: HMONITOR) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x as f32 / 96.0
}

/// Re-reads the open apps and redraws the docks that changed.
fn refresh_all(force: bool) {
    let n = with_state(|st| st.docks.len()).unwrap_or(0);
    for i in 0..n {
        let changed = with_state(|st| {
            let d = &mut st.docks[i];
            let mut groups = apps::groups_on(d.monitor);
            // Keep the user's order: known apps stay in place, new ones go to the end.
            d.order.retain(|e| groups.iter().any(|g| g.exe.eq_ignore_ascii_case(e)));
            for g in &groups {
                if !d.order.iter().any(|e| e.eq_ignore_ascii_case(&g.exe)) {
                    d.order.push(g.exe.clone());
                }
            }
            groups.sort_by_key(|g| d.order.iter().position(|e| e.eq_ignore_ascii_case(&g.exe)));
            let changed = groups != d.groups;
            d.groups = groups;
            changed
        })
        .unwrap_or(false);
        if changed || force {
            paint(i);
        }
    }
    with_state(|st| st.taskbar.hide());
}

/// Draws dock `i` and places it centered at the bottom of its monitor.
fn paint(i: usize) {
    with_state(|st| {
        let State { docks, icons, .. } = st;
        let d = &mut docks[i];
        if d.groups.is_empty() {
            if d.shown {
                unsafe {
                    let _ = ShowWindow(d.hwnd, SW_HIDE);
                }
                d.shown = false;
            }
            return;
        }
        let imgs: Vec<icons::Image> = d.groups.iter().map(|g| icons.get(&g.exe, d.metrics.icon).clone()).collect();
        let refs: Vec<&icons::Image> = imgs.iter().collect();
        let canvas = render::draw(&d.metrics, &refs, d.hover);

        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let _ = GetMonitorInfoW(d.monitor, &mut mi);
        }
        let r = mi.rcMonitor;
        let x = r.left + ((r.right - r.left) - canvas.w as i32) / 2;
        let y = r.bottom - canvas.h as i32;
        update_layered(d.hwnd, x, y, &canvas);
        if !d.shown {
            unsafe {
                let _ = ShowWindow(d.hwnd, SW_SHOWNOACTIVATE);
            }
            d.shown = true;
        }
    });
}

fn update_layered(hwnd: HWND, x: i32, y: i32, c: &render::Canvas) {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: c.w as i32,
                biHeight: -(c.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            std::ptr::copy_nonoverlapping(c.px.as_ptr(), bits as *mut u8, c.px.len());
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pos = POINT { x, y };
            let size = SIZE { cx: c.w as i32, cy: c.h as i32 };
            let src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&pos),
                Some(&size),
                Some(mem),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
}

fn dock_index(hwnd: HWND) -> Option<usize> {
    with_state(|st| st.docks.iter().position(|d| d.hwnd == hwnd)).flatten()
}

/// Icon under a point in window coordinates.
fn hit(d: &DockWin, x: i32) -> Option<usize> {
    (0..d.groups.len()).find(|&i| {
        let left = d.metrics.icon_x(i) as i32 - (d.metrics.gap / 2) as i32;
        let right = left + (d.metrics.icon + d.metrics.gap) as i32;
        x >= left && x < right
    })
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    match msg {
        WM_TIMER if wp.0 == TIMER_REFRESH => {
            refresh_all(false);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            if msg != WM_SETTINGCHANGE {
                rebuild_docks();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(i) = dock_index(hwnd) {
                let repaint = with_state(|st| {
                    let d = &mut st.docks[i];
                    if !d.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        d.tracking = true;
                    }
                    let h = hit(d, x);
                    let changed = h != d.hover;
                    d.hover = h;
                    changed
                });
                if repaint == Some(true) {
                    paint(i);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(i) = dock_index(hwnd) {
                with_state(|st| {
                    st.docks[i].hover = None;
                    st.docks[i].tracking = false;
                });
                paint(i);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            if let Some(group) = group_at(hwnd, x) {
                if msg == WM_LBUTTONUP {
                    actions::activate(&group);
                } else {
                    actions::new_instance(&group);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let group = group_at(hwnd, x);
            show_menu(hwnd, group);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => {
            let created = with_state(|st| st.taskbar_created).unwrap_or(0);
            if created != 0 && msg == created {
                with_state(|st| st.taskbar.hide());
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
    }
}

fn group_at(hwnd: HWND, x: i32) -> Option<AppGroup> {
    let i = dock_index(hwnd)?;
    with_state(|st| {
        let d = &st.docks[i];
        hit(d, x).map(|g| d.groups[g].clone())
    })
    .flatten()
}

fn show_menu(hwnd: HWND, group: Option<AppGroup>) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, text: &str, flags: MENU_ITEM_FLAGS| {
            let t = WideStr::new(text);
            let _ = AppendMenuW(menu, MF_STRING | flags, id, t.pcwstr());
        };
        let sep = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        };
        match &group {
            Some(g) => {
                add(CMD_PIN, "Fixar na dock (em breve)", MF_GRAYED);
                let close = if g.windows.len() > 1 { "Fechar todas as janelas" } else { "Fechar janela" };
                add(CMD_CLOSE, close, MF_ENABLED);
                add(CMD_KILL, "Finalizar tarefa", MF_ENABLED);
                sep();
                add(CMD_ADMIN, "Executar como administrador", MF_ENABLED);
                add(CMD_LOCATION, "Abrir local do arquivo", MF_ENABLED);
            }
            None => {
                add(CMD_TASKMGR, "Gerenciador de Tarefas", MF_ENABLED);
                add(CMD_SETTINGS, "Configurações do kraken", MF_ENABLED);
                if cfg!(debug_assertions) {
                    sep();
                    add(CMD_QUIT, "Sair do kraken (teste)", MF_ENABLED);
                }
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let cmd = cmd.0 as usize;
        match (cmd, &group) {
            (CMD_CLOSE, Some(g)) => actions::close_all(g),
            (CMD_KILL, Some(g)) => actions::kill_tree(g),
            (CMD_ADMIN, Some(g)) => actions::run_as_admin(g),
            (CMD_LOCATION, Some(g)) => actions::open_file_location(g),
            (CMD_TASKMGR, _) => actions::open_task_manager(),
            (CMD_SETTINGS, _) => actions::open_settings(),
            (CMD_QUIT, _) => PostQuitMessage(0),
            _ => {}
        }
    }
}

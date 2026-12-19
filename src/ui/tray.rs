//! The notification window shares Tao's Windows message pump and lives on the UI thread.
use std::cell::Cell;
use tao::{
    dpi::PhysicalSize,
    event_loop::EventLoopProxy,
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, WindowBuilder},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW,
            },
            WindowsAndMessaging::*,
        },
    },
};

const ICON_ID: u16 = 101;
const WM_TRAY: u32 = WM_USER + 1;
const RETRY: usize = 1;
const SHOW: usize = 1001;
const QUIT: usize = 1002;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserEvent {
    Show,
    Quit,
}

pub fn window_icons(builder: WindowBuilder) -> Result<WindowBuilder, tao::window::BadIcon> {
    let small = unsafe { GetSystemMetrics(SM_CXSMICON) } as u32;
    let title = Icon::from_resource(ICON_ID, Some(PhysicalSize::new(small, small)))?;
    let taskbar = Icon::from_resource(ICON_ID, Some(PhysicalSize::new(64, 64)))?;
    Ok(builder
        .with_window_icon(Some(title))
        .with_taskbar_icon(Some(taskbar)))
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    menu: HMENU,
    taskbar_created: u32,
    proxy: EventLoopProxy<UserEvent>,
    registered: Cell<bool>,
}

impl Tray {
    pub fn start(proxy: EventLoopProxy<UserEvent>) -> windows::core::Result<Box<Self>> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let size = GetSystemMetrics(SM_CXSMICON);
            let icon = LoadImageW(
                instance,
                PCWSTR(ICON_ID as usize as *const u16),
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            )?;
            let name = w!("ClashMeowTrayWindow");
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: name,
                hIcon: HICON(icon.0),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_win32());
            }
            // A top-level, hidden tool window receives Explorer's TaskbarCreated broadcast.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                name,
                name,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                instance,
                None,
            )?;
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                hIcon: HICON(icon.0),
                ..Default::default()
            };
            for (dst, src) in data.szTip.iter_mut().zip("Clash Meow".encode_utf16()) {
                *dst = src;
            }
            let tray = Box::new(Self {
                data,
                menu: CreatePopupMenu()?,
                proxy,
                registered: Cell::new(false),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            AppendMenuW(tray.menu, MF_STRING, SHOW, w!("打开 Clash Meow"))?;
            AppendMenuW(tray.menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            AppendMenuW(tray.menu, MF_STRING, QUIT, w!("退出 Clash Meow"))?;
            // The Box keeps this address stable. Drop clears it before destroying the window.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*tray as *const Self as isize);
            tray.register();
            Ok(tray)
        }
    }

    fn register(&self) {
        unsafe {
            let ok = Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool();
            self.registered.set(ok);
            if ok {
                let _ = KillTimer(self.data.hWnd, RETRY);
            } else {
                SetTimer(self.data.hWnd, RETRY, 2000, None);
            }
        }
    }

    pub fn available(&self) -> bool {
        self.registered.get()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let hwnd = self.data.hWnd;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = KillTimer(hwnd, RETRY);
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyMenu(self.menu);
            let _ = DestroyWindow(hwnd);
            // LR_SHARED icon handles are owned by Windows.
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Tray;
    let Some(tray) = pointer.as_ref() else {
        return DefWindowProcW(hwnd, message, wp, lp);
    };
    let event = match message {
        WM_TRAY if matches!(lp.0 as u32, WM_LBUTTONUP | WM_LBUTTONDBLCLK) => Some(UserEvent::Show),
        WM_TRAY if lp.0 as u32 == WM_RBUTTONUP => {
            use crate::language::Language;
            let (show, quit) = match crate::language::current() {
                Language::Simplified => (w!("打开 Clash Meow"), w!("退出 Clash Meow")),
                Language::Traditional => (w!("開啟 Clash Meow"), w!("結束 Clash Meow")),
                Language::English => (w!("Open Clash Meow"), w!("Quit Clash Meow")),
                Language::Japanese => (w!("Clash Meow を開く"), w!("Clash Meow を終了")),
            };
            let _ = ModifyMenuW(tray.menu, SHOW as u32, MF_BYCOMMAND | MF_STRING, SHOW, show);
            let _ = ModifyMenuW(tray.menu, QUIT as u32, MF_BYCOMMAND | MF_STRING, QUIT, quit);
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                tray.menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                point.x,
                point.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            None
        }
        WM_COMMAND if wp.0 & 0xffff == SHOW => Some(UserEvent::Show),
        WM_COMMAND if wp.0 & 0xffff == QUIT => Some(UserEvent::Quit),
        WM_TIMER if wp.0 == RETRY => {
            tray.register();
            None
        }
        id if id != 0 && id == tray.taskbar_created => {
            tray.register();
            None
        }
        _ => return DefWindowProcW(hwnd, message, wp, lp),
    };
    if let Some(event) = event {
        let _ = tray.proxy.send_event(event);
    }
    LRESULT(0)
}
#[cfg(test)]
mod tests {
    use super::*;
    use tao::{
        event::Event,
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::{
            run_return::EventLoopExtRunReturn,
            windows::{EventLoopBuilderExtWindows, WindowExtWindows},
        },
    };
    use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};

    // Requires an interactive desktop with Explorer. No network or proxy changes.
    #[test]
    #[ignore = "requires Windows Explorer"]
    fn native_icons_and_tray() {
        let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
            .with_any_thread(true)
            .build();
        let window = window_icons(WindowBuilder::new().with_visible(false))
            .unwrap()
            .build(&event_loop)
            .unwrap();
        let tray = Tray::start(event_loop.create_proxy()).unwrap();
        let hwnd = tray.data.hWnd;
        let id = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: tray.data.uID,
            ..Default::default()
        };
        unsafe {
            for slot in [ICON_SMALL, ICON_BIG] {
                let icon = SendMessageW(
                    HWND(window.hwnd() as _),
                    WM_GETICON,
                    WPARAM(slot as _),
                    LPARAM(0),
                );
                assert_ne!(icon.0, 0, "window icon {slot}");
            }
            assert!(tray.available());
            assert_ne!(tray.taskbar_created, 0);
            let rect = Shell_NotifyIconGetRect(&id);
            println!("Explorer initial tray location: {rect:?}");
            assert!(Shell_NotifyIconW(NIM_DELETE, &tray.data).as_bool());
            SendMessageW(hwnd, tray.taskbar_created, WPARAM(0), LPARAM(0));
            assert!(tray.available());
            println!(
                "Explorer restored tray location: {:?}",
                Shell_NotifyIconGetRect(&id)
            );
            assert_eq!(GetMenuItemCount(tray.menu), 3);
            PostMessageW(hwnd, WM_TRAY, WPARAM(1), LPARAM(WM_LBUTTONUP as _)).unwrap();
            PostMessageW(hwnd, WM_COMMAND, WPARAM(SHOW), LPARAM(0)).unwrap();
            PostMessageW(hwnd, WM_COMMAND, WPARAM(QUIT), LPARAM(0)).unwrap();
        }
        let mut events = Vec::new();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        event_loop.run_return(|event, _, flow| {
            *flow = ControlFlow::WaitUntil(until);
            if let Event::UserEvent(e) = event {
                events.push(e);
            }
            if events.last() == Some(&UserEvent::Quit) || std::time::Instant::now() >= until {
                *flow = ControlFlow::Exit;
            }
        });
        assert_eq!(events, [UserEvent::Show, UserEvent::Show, UserEvent::Quit]);
        drop(tray);
        unsafe {
            assert!(!IsWindow(hwnd).as_bool());
        }
    }
}

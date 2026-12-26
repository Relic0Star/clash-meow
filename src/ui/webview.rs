use tao::{
    event::{Event, WindowEvent},
    event_loop::ControlFlow,
    platform::run_return::EventLoopExtRunReturn,
    window::{Window, WindowBuilder},
};
use wry::{WebContext, WebView, WebViewBuilder};

#[cfg(windows)]
#[path = "tray.rs"]
mod tray;

// The native host keeps its size, position and taskbar identity. The page owns
// the browser, not the other way around. Drop the controller before its context.
struct Page {
    view: WebView,
    _context: WebContext,
}

#[cfg(windows)]
fn bounds(size: tao::dpi::PhysicalSize<u32>) -> wry::Rect {
    wry::Rect {
        size: size.into(),
        ..Default::default()
    }
}

fn open(window: &Window, port: u16) -> Result<Page, Box<dyn std::error::Error>> {
    let mut dir = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ClashMeow")
        .join("WebView2");
    if port != 9090 {
        dir.set_file_name(format!("WebView2-{port}"));
    }
    std::fs::create_dir_all(&dir)?;
    let mut context = WebContext::new(Some(dir));
    let builder = WebViewBuilder::with_web_context(&mut context)
        .with_url(format!("http://127.0.0.1:{port}/"));
    // Wry 0.46 destroys the container HWND on drop only for a child view.
    // A regular build would leave a hidden child behind on every close.
    #[cfg(windows)]
    let view = builder
        .with_initialization_script("window.__MEOW_DESKTOP__ = true;")
        .with_bounds(bounds(window.inner_size()))
        .build_as_child(window)?;
    #[cfg(not(windows))]
    let view = builder.build(window)?;
    Ok(Page {
        view,
        _context: context,
    })
}

#[cfg(windows)]
fn restore(page: &mut Option<Page>, window: &Window, port: u16) {
    if page.is_none() {
        match open(window, port) {
            Ok(created) => *page = Some(created),
            Err(error) => {
                // Keep the core, tray and any active network protection alive.
                // A later Show can retry even if the runtime was briefly busy.
                eprintln!("WebView2: {error}");
                use crate::language::{current, Language};
                use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
                let text = match current() {
                    Language::Simplified => w!("无法打开 WebView2 界面。请稍后从托盘重试。"),
                    Language::Traditional => w!("無法開啟 WebView2 介面。請稍後從系統匣重試。"),
                    Language::English => w!("Could not open WebView2. Try again from the tray."),
                    Language::Japanese => {
                        w!("WebView2 を開けません。トレイから再試行してください。")
                    }
                };
                unsafe { MessageBoxW(None, text, w!("Clash Meow"), MB_ICONERROR | MB_OK) };
                return;
            }
        }
    }
    window.set_visible(true);
    window.set_minimized(false);
    window.set_focus();
    if let Some(page) = page {
        let _ = page.view.focus();
    }
}

pub fn run(port: u16, start_in_tray: bool) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let mut event_loop =
        tao::event_loop::EventLoopBuilder::<tray::UserEvent>::with_user_event().build();
    #[cfg(not(windows))]
    let mut event_loop = tao::event_loop::EventLoop::new();

    #[cfg(windows)]
    let mut tray = tray::Tray::start(event_loop.create_proxy()).ok();
    #[cfg(windows)]
    {
        let events = event_loop.create_proxy();
        crate::updates::register_exit(move || events.send_event(tray::UserEvent::Quit).is_ok());
    }

    let builder = WindowBuilder::new()
        .with_title("Clash Meow")
        .with_inner_size(tao::dpi::LogicalSize::new(1382.0, 760.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(980.0, 640.0));
    #[cfg(windows)]
    let builder = tray::window_icons(builder)?;
    #[cfg(windows)]
    let hidden = start_in_tray && tray.as_ref().is_some_and(|t| t.available());
    #[cfg(not(windows))]
    let hidden = false;
    let window = builder.with_visible(!hidden).build(&event_loop)?;
    let mut page = if hidden {
        None
    } else {
        Some(open(&window, port)?)
    };
    #[cfg(windows)]
    let mut taskbar_restore = false;

    // Borrow the host so that the controller is always released on the UI
    // thread before the native window, including during an in-app update.
    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                #[cfg(windows)]
                {
                    taskbar_restore = !tray.as_ref().is_some_and(|t| t.available());
                    if taskbar_restore {
                        // Without Explorer, leave a native restore target on the taskbar.
                        window.set_minimized(true);
                    } else {
                        window.set_visible(false);
                    }
                    drop(page.take());
                }
                #[cfg(not(windows))]
                {
                    *control_flow = ControlFlow::Exit;
                }
            }
            #[cfg(windows)]
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } if size.width != 0 && size.height != 0 => {
                if taskbar_restore && !window.is_minimized() {
                    taskbar_restore = false;
                    restore(&mut page, &window, port);
                }
                if let Some(page) = &page {
                    let _ = page.view.set_bounds(bounds(size));
                }
            }
            #[cfg(windows)]
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                ..
            } => {
                if let Some(page) = &page {
                    let _ = page.view.focus();
                }
            }
            #[cfg(windows)]
            Event::UserEvent(tray::UserEvent::Show) => {
                taskbar_restore = false;
                restore(&mut page, &window, port);
            }
            #[cfg(windows)]
            Event::UserEvent(tray::UserEvent::Quit) => {
                drop(page.take());
                drop(tray.take());
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
    drop(page.take());
    Ok(())
}

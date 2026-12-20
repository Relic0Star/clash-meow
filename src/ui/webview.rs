use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::WindowBuilder,
};
use wry::{WebContext, WebViewBuilder};

#[cfg(windows)]
#[path = "tray.rs"]
mod tray;

#[cfg(not(windows))]
fn make_event_loop() -> tao::event_loop::EventLoop<()> {
    tao::event_loop::EventLoop::new()
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let mut event_loop = EventLoopBuilder::<tray::UserEvent>::with_user_event().build();
    #[cfg(not(windows))]
    let mut event_loop = make_event_loop();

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
    let window = builder.build(&event_loop)?;
    let webview_data_dir = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or(std::env::temp_dir())
        .join("ClashMeow\\WebView2");
    std::fs::create_dir_all(&webview_data_dir)?;
    let mut web_context = WebContext::new(Some(webview_data_dir));
    let _webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_url("http://127.0.0.1:9090/")
        .build(&window)?;

    // Return to main on tray exit so the managed Meow child is stopped and reaped.
    event_loop.run_return(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                #[cfg(windows)]
                if tray.as_ref().is_some_and(|t| t.available()) {
                    let _ = _webview.set_visible(false);
                    window.set_visible(false);
                } else {
                    // Keep the app reachable when Explorer cannot register a notification icon.
                    window.set_minimized(true);
                }
                #[cfg(not(windows))]
                {
                    *control_flow = ControlFlow::Exit;
                }
            }
            #[cfg(windows)]
            Event::UserEvent(tray::UserEvent::Show) => {
                window.set_visible(true);
                let _ = _webview.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            #[cfg(windows)]
            Event::UserEvent(tray::UserEvent::Quit) => {
                drop(tray.take());
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
    Ok(())
}

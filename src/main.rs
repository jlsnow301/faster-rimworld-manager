mod backend;
mod shell;
mod workspace;

use gpui_kit::*;

fn main() -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let runtime_handle = runtime.handle().clone();
    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        shell::bind_keys(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1260.), px(800.)),
                cx,
            ))),
            window_min_size: Some(size(px(860.), px(550.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Faster RimWorld Manager".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        match open_window(options, cx, |window, cx| {
            cx.new(|cx| shell::Shell::new(window, runtime_handle, cx))
        }) {
            Ok(_) => cx.activate(true),
            Err(error) => {
                eprintln!("Could not open Faster RimWorld Manager: {error}");
                cx.quit();
            }
        }
    });
    drop(runtime);
    Ok(())
}

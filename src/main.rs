mod backend;
mod shell;
mod workspace;

use std::borrow::Cow;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

assets::icon_assets!(
    ModIcons,
    [Gamepad2, Crown, Dna, Ghost, Rocket, Download, CircleMinus]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ModIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => assets::Assets.load(path),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
        let mut paths = assets::Assets.list(prefix)?;
        paths.extend(ModIcons.list(prefix)?);
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }
}

fn set_theme(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| theme.overlay = theme.overlay.alpha(0.55));
}

fn main() -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let runtime_handle = runtime.handle().clone();
    application().with_assets(AppAssets).run(move |cx| {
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
            set_theme(window.appearance().into(), cx);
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

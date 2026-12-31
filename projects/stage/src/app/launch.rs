//! 打开暗色窗口并把启动数据交给 `StageEditor`。

use std::{cell::RefCell, rc::Rc};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

use super::{editor::StageEditor, startup::Startup};

/// 初始化 gpui-kit，切暗色主题，打开固定标题的编辑窗口。
pub fn run(startup: Startup) -> anyhow::Result<()> {
    let (width, height) = startup.size;
    let startup = Rc::new(RefCell::new(Some(startup)));
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            let mut options = WindowOptions::default();
            options.window_min_size = Some(size(px(720.), px(480.)));
            options.window_bounds = Some(WindowBounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ));
            options.titlebar = Some(TitlebarOptions {
                title: Some("Stage Editor — P6".into()),
                ..Default::default()
            });
            let startup = Rc::clone(&startup);
            gpui_kit::open_window(options, cx, move |window, cx| {
                let startup = startup.borrow_mut().take().expect("窗口只创建一次");
                cx.new(|cx| StageEditor::new(window, cx, startup))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

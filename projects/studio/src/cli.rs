use std::path::PathBuf;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use crate::{
    app::StudioPrototype,
    face, face_annotate, face_annotation_overlay, face_bones, face_pose, face_shot,
    faceit_landmarks, hand_bake, pose_detect,
    hand_landmarker, loader, pose, runtime,
    face_shot::FaceShotOptions,
    ui::palette,
};

fn selected_model() -> PathBuf {
    runtime::model_path().unwrap_or_else(|error| { eprintln!("{error:#}"); std::process::exit(1) })
}

fn resource_path(relative: &str) -> PathBuf {
    match runtime::resource(relative) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("resource lookup failed: {error:#}");
            std::process::exit(1);
        }
    }
}

fn check_diagnostic_output(path: &std::path::Path) {
    if let Err(error) = runtime::validate_output_path(path) {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn diagnostic_dir(relative: &str) -> PathBuf {
    let root = crate::project::workdir().unwrap_or_else(|error| {
        eprintln!("无法定位工作目录：{error:#}");
        std::process::exit(1);
    });
    let dir = root.join("tests").join(relative);
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| {
        eprintln!("无法创建诊断目录 {}：{error}", dir.display());
        std::process::exit(1);
    });
    dir
}

/// Parse `x,y,z` in scene space for `--center`.
fn parse_vec3(text: &str) -> Option<glam::Vec3> {
    let parts: Vec<f32> = text
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [x, y, z] => Some(glam::Vec3::new(*x, *y, *z)),
        _ => None,
    }
}

/// Parse `1400x800` for `STUDIO_WINDOW_SIZE`.
fn parse_window_size(text: &str) -> Option<Bounds<Pixels>> {
    let (width, height) = text.split_once('x')?;
    let width = width.trim().parse::<f32>().ok()?;
    let height = height.trim().parse::<f32>().ok()?;
    if width < 900.0 || height < 560.0 {
        return None;
    }
    Some(Bounds::new(point(px(0.), px(0.)), size(px(width), px(height))))
}

pub(crate) use model_core::loader::mouth::build_faceit_locators;

#[path = "binding_cli.rs"]
mod binding_cli;

fn face_output(model: &std::path::Path, suffix: &str) -> PathBuf {
    crate::regen::face_artifact(model, suffix).unwrap_or_else(|error| {
        eprintln!("无法定位工程数据：{error:#}");
        std::process::exit(1)
    })
}

mod model;
mod snapshots;
mod parts;
mod landmarks;
mod hands;
mod portrait;

pub(crate) fn run() {
    let mut args: Vec<String> = std::env::args().collect();
    let input_index = args.iter().position(|s| s == "--input");
    if let Some(i) = input_index {
        let result = args.get(i + 1).ok_or_else(|| anyhow::anyhow!("--input 需要 GLB 路径"))
            .and_then(|path| runtime::select_model(std::path::Path::new(path)));
        if let Err(error) = result { eprintln!("导入失败: {error:#}"); std::process::exit(1); }
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|s| s == "--body-node") {
        let Some(index) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) else {
            eprintln!("--body-node 需要节点编号"); std::process::exit(1);
        };
        let _ = runtime::BODY_NODE_INDEX.set(index);
        args.drain(i..=i + 1);
    }
    match binding_cli::configure(&mut args) {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => { eprintln!("绑定失败: {error:#}"); std::process::exit(1); }
    }
    // Keep the original first-match priority when multiple command flags are supplied.
    if model::dispatch(&args)
        || snapshots::dispatch(&args)
        || parts::dispatch(&args)
        || landmarks::dispatch(&args)
        || hands::dispatch(&args)
        || portrait::dispatch(&args)
    {
        return;
    }

    // Run ARP checks on the explicitly selected GLB.
    if std::env::args().any(|arg| arg == "--check") {
        let model_path = selected_model();
        match model_core::arp::runtime::run_runtime_check(&model_path) {
            Ok(outcome) => {
                println!("{}", outcome.report);
                model_core::arp::runtime::emit_runtime_check(
                    &outcome,
                    "arp-body-runtime-report.txt",
                );
                if !outcome.pending_passed {
                    eprintln!(
                        "unconfirmed parts FAILED: confirm the category, or register the part \
                         in face::parts::ACCEPTED_PENDING_PARTS if it is a known deferred gap"
                    );
                }
                if !outcome.weights_passed {
                    eprintln!("ARP runtime weight slot checks FAILED");
                }
                if !outcome.head_pose_passed {
                    eprintln!("head.x follow checks FAILED");
                }
                if !outcome.passed {
                    std::process::exit(1);
                }
            }
            Err(error) => {
                eprintln!("ARP runtime check failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Resolve the native library before GPUI starts its worker threads.
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("自动标注运行库未就绪：{error:#}");
    }

    // AllAssets carries the full Lucide catalog (including lock-keyhole for
    // the topbar fixed-view toggle); the curated default bundle omits it.
    application().with_assets(assets::AllAssets).run(|cx| {
        init(cx);
        // Studio is a dark workspace; `init` defaults to Light. See the frozen
        // style contract in ../../规范/UI-样式规范-gpui-kit-1.0.md.
        Theme::change(ThemeMode::Dark, None, cx);
        // Align the component theme tokens with the studio palette from the
        // topbar design draft, so inputs, sliders and popups inherit the same
        // blue-gray surfaces and accent as the hand-built chrome.
        Theme::update(cx, |theme| {
            let fg = palette::fg();
            let accent = palette::accent();
            theme.colors.background = palette::bg();
            theme.colors.foreground = fg;
            theme.colors.border = palette::border();
            theme.colors.input = palette::input();
            theme.colors.muted = palette::panel();
            theme.colors.muted_foreground = palette::muted();
            theme.colors.accent = accent;
            theme.colors.accent_foreground = palette::accent_fg();
            theme.colors.primary = accent;
            theme.colors.primary_foreground = palette::accent_fg();
            theme.colors.primary_hover = rgb(0x6aa0f9).into();
            theme.colors.primary_active = rgb(0x3f7fe8).into();
            theme.colors.secondary = palette::control();
            theme.colors.secondary_foreground = fg;
            theme.colors.secondary_hover = rgb(0x424651).into();
            theme.colors.secondary_active = rgb(0x2f333c).into();
            theme.colors.popover = palette::card();
            theme.colors.popover_foreground = fg;
            theme.colors.list_hover = palette::hover();
            theme.colors.list_active = accent.alpha(0.22);
            theme.colors.list_active_border = accent;
            theme.colors.tab_foreground = palette::muted();
            theme.colors.tab_active_foreground = fg;
            theme.colors.success = palette::success();
            theme.colors.success_foreground = palette::success();
            theme.colors.warning = palette::warning();
            theme.colors.warning_foreground = palette::warning();
            theme.colors.danger = palette::danger();
            theme.colors.danger_foreground = palette::danger();
            theme.colors.ring = accent;
            theme.colors.selection = accent.alpha(0.3);
            theme.colors.scrollbar = palette::hover();
            theme.colors.scrollbar_thumb = hsla(0.0, 0.0, 1.0, 0.15);
            theme.colors.scrollbar_thumb_hover = hsla(0.0, 0.0, 1.0, 0.25);
        });
        let mut options = WindowOptions::default();
        options.window_min_size = Some(size(px(900.), px(560.)));
        // `STUDIO_WINDOW_SIZE=1400x800` opens at an explicit size. Used for
        // screenshot verification on displays narrower than the default window,
        // where the inspector would otherwise start off-screen.
        if let Some(bounds) = std::env::var_os("STUDIO_WINDOW_SIZE")
            .and_then(|value| value.to_str().and_then(parse_window_size))
        {
            options.window_bounds = Some(WindowBounds::Windowed(bounds));
        }
        options.titlebar = Some(TitlebarOptions {
            title: Some("Model Bones Studio — Viewport Check".into()),
            ..Default::default()
        });
        open_window(options, cx, |window, cx| {
            cx.new(|cx| StudioPrototype::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}

#[path="generate.rs"]
pub(crate) mod generate;

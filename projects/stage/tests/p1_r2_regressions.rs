//! P1 R2 回归：输入输出路径冲突预检与外部输入记录。
//!
//! 预检测试不需要 GPU；CLI 成功路径使用 --inspect，失败路径在渲染前即被预检拦截。
//! 运行目录在 workspace/tests/stage/P1/unit 下独占创建，退出时只删除本轮登记的文件。

mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use stage::{
    asset::declared_external_inputs,
    preflight::{self, IoPath},
};
use support::{TestRunDir, write_external_texture_gltf, write_pair_glb};

fn png_fixture() -> Vec<u8> {
    stage::image_io::encode_png(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 255, 255, 0, 255,
        ],
    )
    .expect("编码夹具 PNG 失败")
}

fn stage_command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_stage"))
}

fn run_stage(args: &[String]) -> std::process::Output {
    stage_command()
        .args(args)
        .output()
        .expect("启动 stage 二进制失败")
}

fn code(output: &std::process::Output) -> i32 {
    output
        .status
        .code()
        .unwrap_or_else(|| panic!("进程被终止：{:?}", output.status))
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn path_text(path: &Path) -> String {
    path.display().to_string()
}

fn io_input(label: &str, path: &Path) -> IoPath {
    IoPath::new(label, path)
}

fn io_output(label: &str, path: &Path) -> IoPath {
    IoPath::new(label, path)
}

/// 生成含外部 bin 与外部贴图的 glTF 夹具，返回 gltf、bin、贴图路径。
fn write_external_fixture(run: &TestRunDir, stem: &str) -> (PathBuf, PathBuf, PathBuf) {
    let gltf = run.file(&format!("{stem}.gltf"));
    let bin = run.file("data.bin");
    let image = run.file("albedo.png");
    write_external_texture_gltf(&gltf, "albedo.png").unwrap();
    assert!(bin.is_file(), "夹具应写出 data.bin");
    fs::write(&image, png_fixture()).unwrap();
    (gltf, bin, image)
}

#[test]
fn preflight_rejects_output_output_conflicts_for_uncreated_files() {
    let run = TestRunDir::acquire("r2-output-conflict");
    let first = run.file("same.png");
    let direct = io_output("--output", &first);
    let same_spelling = io_output("--report", &first);
    let error = preflight::check_io(&[], &[direct.clone(), same_spelling]).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("输出") && message.contains("路径冲突"),
        "{message}"
    );
    assert!(!first.exists(), "冲突时不得写出任何文件");

    let dotted = run.path().join(".").join("same.png");
    let error = preflight::check_io(&[], &[direct, io_output("--report", &dotted)]).unwrap_err();
    assert!(format!("{error:#}").contains("路径冲突"));

    let missing_parent = run.path().join("future").join("..").join("same.png");
    let error = preflight::check_io(
        &[],
        &[
            io_output("--output", &first),
            io_output("--report", &missing_parent),
        ],
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("路径冲突"));

    if cfg!(windows) {
        let upper = run.path().join("SAME.PNG");
        let error = preflight::check_io(
            &[],
            &[
                io_output("--output", &run.path().join("same.png")),
                io_output("--report", &upper),
            ],
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("路径冲突"),
            "Windows 大小写等价应判冲突"
        );
    }

    let distinct = run.file("other.png");
    preflight::check_io(
        &[],
        &[
            io_output("--output", &first),
            io_output("--report", &distinct),
        ],
    )
    .expect("互不相同的未创建输出应通过预检");
    assert!(!first.exists() && !distinct.exists(), "预检本身不创建文件");
}

#[test]
fn preflight_rejects_output_input_conflicts_by_path_and_file_identity() {
    let run = TestRunDir::acquire("r2-input-conflict");
    let input = run.file("model.glb");
    fs::write(&input, b"original-bytes").unwrap();
    let inputs = [io_input("--asset test", &input)];

    let direct = io_output("--output", &input);
    let error = preflight::check_io(&inputs, &[direct]).unwrap_err();
    assert!(format!("{error:#}").contains("路径冲突"));
    assert_eq!(fs::read(&input).unwrap(), b"original-bytes");

    let dotted = run.path().join(".").join("model.glb");
    let error = preflight::check_io(&inputs, &[io_output("--report", &dotted)]).unwrap_err();
    assert!(format!("{error:#}").contains("路径冲突"));

    let missing_parent = run.path().join("future").join("..").join("model.glb");
    let error =
        preflight::check_io(&inputs, &[io_output("--output", &missing_parent)]).unwrap_err();
    assert!(format!("{error:#}").contains("路径冲突"));

    if cfg!(windows) {
        let upper = run.path().join("MODEL.GLB");
        let error = preflight::check_io(&inputs, &[io_output("--output", &upper)]).unwrap_err();
        assert!(format!("{error:#}").contains("路径冲突"));
    }

    let hard_link = run.file("model-hardlink.glb");
    fs::hard_link(&input, &hard_link).expect("创建硬链接失败");
    let error = preflight::check_io(&inputs, &[io_output("--output", &hard_link)]).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("文件身份"), "{message}");
    assert_eq!(fs::read(&input).unwrap(), b"original-bytes");
    assert_eq!(fs::read(&hard_link).unwrap(), b"original-bytes");

    let output = run.file("out.png");
    preflight::check_io(&inputs, &[io_output("--output", &output)])
        .expect("输出与输入不同应通过预检");
    assert!(!output.exists());

    // 输入之间指向同一文件是合法的：同一资产可被多个标签引用。
    let mut all_inputs = inputs.to_vec();
    all_inputs.push(io_input("--compare", &input));
    preflight::check_io(&all_inputs, &[io_output("--output", &output)])
        .expect("输入之间等价不构成写冲突");
}

#[test]
fn declared_external_inputs_cover_external_bin_and_texture() {
    let run = TestRunDir::acquire("r2-external-inputs");
    let (gltf, bin, image) = write_external_fixture(&run, "external");
    let inputs = declared_external_inputs(&gltf);
    assert!(
        inputs.iter().any(|path| path.ends_with("data.bin")),
        "{inputs:?}"
    );
    assert!(
        inputs.iter().any(|path| path.ends_with("albedo.png")),
        "{inputs:?}"
    );
    assert_eq!(inputs.len(), 2);

    let mut all_inputs = vec![io_input("--asset table", &gltf)];
    for (index, path) in inputs.iter().enumerate() {
        all_inputs.push(io_input(&format!("外部资源 #{index}"), path));
    }

    let bin_before = fs::read(&bin).unwrap();
    let image_before = fs::read(&image).unwrap();
    for target in [&bin, &image] {
        let error = preflight::check_io(&all_inputs, &[io_output("--output", target)]).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("路径冲突") && message.contains("外部资源"),
            "{message}"
        );
    }
    assert_eq!(fs::read(&bin).unwrap(), bin_before);
    assert_eq!(fs::read(&image).unwrap(), image_before);
}

#[test]
fn cli_scene_output_conflicts_with_asset_copy_without_changing_bytes() {
    let run = TestRunDir::acquire("r2-cli-asset-copy");
    let copy = run.file("copy.glb");
    write_pair_glb(&copy, &png_fixture()).unwrap();
    let before = fs::read(&copy).unwrap();

    let output = run_stage(&[
        "--headless".into(),
        "--size".into(),
        "320x180".into(),
        "--asset".into(),
        format!("test={}", path_text(&copy)),
        "--instance".into(),
        "obj=test".into(),
        "--output".into(),
        path_text(&copy),
    ]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("路径冲突"), "{}", stderr(&output));
    assert_eq!(fs::read(&copy).unwrap(), before, "原文件字节必须保持不变");
}

#[test]
fn cli_scene_output_and_report_same_path_fails_without_partial_write() {
    let run = TestRunDir::acquire("r2-cli-overlap");
    let overlap = run.file("overlap.png");
    fs::write(&overlap, b"old-report-or-image").unwrap();
    let before = fs::read(&overlap).unwrap();

    let output = run_stage(&[
        "--headless".into(),
        "--size".into(),
        "32x18".into(),
        "--output".into(),
        path_text(&overlap),
        "--report".into(),
        path_text(&overlap),
    ]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("路径冲突"), "{}", stderr(&output));
    assert_eq!(fs::read(&overlap).unwrap(), before);

    let missing = run.file("missing.png");
    let output = run_stage(&[
        "--headless".into(),
        "--size".into(),
        "32x18".into(),
        "--output".into(),
        path_text(&missing),
        "--report".into(),
        path_text(&missing),
    ]);
    assert_eq!(code(&output), 1);
    assert!(!missing.exists(), "冲突时不得先写出 PNG 或报告");
}

#[test]
fn cli_scene_output_conflicts_with_compare_and_reload_inputs() {
    let run = TestRunDir::acquire("r2-cli-compare-reload");
    let baseline = run.file("baseline.png");
    fs::write(&baseline, b"baseline-bytes").unwrap();
    let before = fs::read(&baseline).unwrap();
    let output = run_stage(&[
        "--headless".into(),
        "--size".into(),
        "32x18".into(),
        "--output".into(),
        path_text(&baseline),
        "--compare".into(),
        path_text(&baseline),
    ]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("--compare"), "{}", stderr(&output));
    assert_eq!(fs::read(&baseline).unwrap(), before);

    let asset_copy = run.file("asset-copy.glb");
    let reload_copy = run.file("reload-copy.glb");
    write_pair_glb(&asset_copy, &png_fixture()).unwrap();
    write_pair_glb(&reload_copy, &png_fixture()).unwrap();
    let asset_before = fs::read(&asset_copy).unwrap();
    let reload_before = fs::read(&reload_copy).unwrap();
    let output = run_stage(&[
        "--headless".into(),
        "--size".into(),
        "32x18".into(),
        "--asset".into(),
        format!("chair={}", path_text(&asset_copy)),
        "--reload".into(),
        format!("chair={}", path_text(&reload_copy)),
        "--output".into(),
        path_text(&reload_copy),
    ]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("--reload"), "{}", stderr(&output));
    assert_eq!(fs::read(&reload_copy).unwrap(), reload_before);
    assert_eq!(fs::read(&asset_copy).unwrap(), asset_before);
}

#[test]
fn cli_scene_output_conflicts_with_external_bin_and_texture() {
    let run = TestRunDir::acquire("r2-cli-external");
    let (gltf, bin, image) = write_external_fixture(&run, "table");
    let bin_before = fs::read(&bin).unwrap();
    let image_before = fs::read(&image).unwrap();

    for target in [&bin, &image] {
        let output = run_stage(&[
            "--headless".into(),
            "--size".into(),
            "32x18".into(),
            "--asset".into(),
            format!("table={}", path_text(&gltf)),
            "--output".into(),
            path_text(target),
        ]);
        assert_eq!(code(&output), 1, "{}", stderr(&output));
        assert!(stderr(&output).contains("路径冲突"), "{}", stderr(&output));
        assert!(stderr(&output).contains("外部资源"), "{}", stderr(&output));
    }
    assert_eq!(fs::read(&bin).unwrap(), bin_before);
    assert_eq!(fs::read(&image).unwrap(), image_before);
}

#[test]
fn cli_inspect_report_conflicts_with_input_and_external_resources() {
    let run = TestRunDir::acquire("r2-cli-inspect-conflict");
    let (gltf, bin, image) = write_external_fixture(&run, "inspect");
    let gltf_before = fs::read(&gltf).unwrap();
    let bin_before = fs::read(&bin).unwrap();
    let image_before = fs::read(&image).unwrap();

    for target in [&gltf, &bin, &image] {
        let output = run_stage(&[
            "--headless".into(),
            "--inspect".into(),
            path_text(&gltf),
            "--report".into(),
            path_text(target),
        ]);
        assert_eq!(code(&output), 1, "{}", stderr(&output));
        assert!(stderr(&output).contains("路径冲突"), "{}", stderr(&output));
    }
    assert_eq!(fs::read(&gltf).unwrap(), gltf_before);
    assert_eq!(fs::read(&bin).unwrap(), bin_before);
    assert_eq!(fs::read(&image).unwrap(), image_before);

    // 等价写法：未创建的子目录经 .. 仍指向外部贴图。
    let dotted = run.path().join("future").join("..").join("albedo.png");
    let output = run_stage(&[
        "--headless".into(),
        "--inspect".into(),
        path_text(&gltf),
        "--report".into(),
        path_text(&dotted),
    ]);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert_eq!(fs::read(&image).unwrap(), image_before);
}

#[test]
fn cli_inspect_distinct_report_succeeds_and_keeps_inputs_unchanged() {
    let run = TestRunDir::acquire("r2-cli-inspect-success");
    let (gltf, bin, image) = write_external_fixture(&run, "inspect-ok");
    let gltf_before = fs::read(&gltf).unwrap();
    let bin_before = fs::read(&bin).unwrap();
    let image_before = fs::read(&image).unwrap();
    let report = run.file("inspect.json");

    let output = run_stage(&[
        "--headless".into(),
        "--inspect".into(),
        path_text(&gltf),
        "--report".into(),
        path_text(&report),
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let text = fs::read_to_string(&report).expect("应写出检查报告");
    assert!(text.contains("\"path\""), "{text}");
    assert!(text.contains("\"primitives\":1"), "{text}");
    assert_eq!(fs::read(&gltf).unwrap(), gltf_before);
    assert_eq!(fs::read(&bin).unwrap(), bin_before);
    assert_eq!(fs::read(&image).unwrap(), image_before);
}

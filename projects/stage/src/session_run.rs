//! 编辑会话脚本执行：读取脚本、预检输入输出、逐行执行并写出报告。
//!
//! 入口层负责文件读写与报告；会话、命令与权限都在 stage 库的编辑层里。

use std::{fs, path::Path, sync::Arc};

use anyhow::{Context, Result, bail};

use stage::{
    asset::{AssetCache, AssetData},
    cli::SessionArgs,
    editor::{
        EditorSession, ScriptLine, StepOutcome, parse_script, run_script_with_host, state_summary,
    },
    image_io, persist,
    preflight::IoPath,
    script_io::ScriptIo,
};

/// 执行一份编辑脚本。任何一行未通过都返回错误，报告在返回前写完。
pub fn run(args: &SessionArgs) -> Result<()> {
    let text = fs::read_to_string(&args.script)
        .with_context(|| format!("读取脚本 {} 失败", args.script.display()))?;
    let lines = parse_script(&text)?;
    preflight(&args.script, &lines, args.report.as_deref())?;

    let mut session = EditorSession::new(args.mode);
    session.set_viewport(args.size.0, args.size.1)?;
    match stage::environment::host_local_time() {
        Ok(sample) => {
            if let Err(error) = session.set_host_time_sample(sample) {
                eprintln!("stage: 宿主时间样本无效：{error:#}");
            }
        }
        Err(error) => eprintln!("stage: 宿主时间采样失败：{error:#}"),
    }
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| -> Result<Arc<AssetData>> { cache.load(path) };
    let mut host = persist::FileHost;
    let outcomes = run_script_with_host(&mut session, &lines, &mut loader, args.size, &mut host);

    for outcome in &outcomes {
        println!(
            "[行 {:>3}] {} | {} | {}",
            outcome.line,
            if outcome.ok { "通过" } else { "失败" },
            outcome.source,
            outcome.detail
        );
    }
    let summary = state_summary(&session);
    println!("最终状态：{summary}");

    if let Some(path) = &args.report {
        let json = report_json(args, &outcomes, &summary);
        image_io::write_atomic(path, json.as_bytes())?;
        println!("report: {} ({} bytes)", path.display(), json.len());
    }

    let failed = outcomes.iter().filter(|outcome| !outcome.ok).count();
    if failed > 0 {
        bail!("脚本中有 {failed} 行未通过");
    }
    Ok(())
}

/// 写入前统一预检：脚本、资产及其 glTF 外部缓冲与贴图是输入，报告是输出。
///
/// 资产输入与 `main.rs` 的场景、检查模式共用 `push_asset_inputs`：主文件之外，
/// 文档声明的外部 bin 与贴图同样算输入。报告路径与它们规范化等价、互为硬链接
/// 或互为必需目录时，一律在首次写入前拒绝，脚本失败也不会覆盖输入。
fn preflight(script: &Path, lines: &[ScriptLine], report: Option<&Path>) -> Result<()> {
    let mut io = ScriptIo::new();
    io.add_input(IoPath::new("--session", script));
    for line in lines {
        io.apply_step(&line.step);
    }
    if let Some(path) = report {
        io.add_output(IoPath::new("--report", path));
    }
    io.check()
}

/// 逐行结果与最终状态，写成 JSON 供复核。
fn report_json(args: &SessionArgs, outcomes: &[StepOutcome], summary: &str) -> String {
    let mut out = String::from("{\"script\":");
    push_string(&mut out, &args.script.display().to_string());
    out.push_str(",\"size\":[");
    out.push_str(&format!("{},{}", args.size.0, args.size.1));
    out.push_str("],\"steps\":[");
    for (index, outcome) in outcomes.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"line\":{},\"ok\":{},\"source\":",
            outcome.line, outcome.ok
        ));
        push_string(&mut out, &outcome.source);
        out.push_str(",\"detail\":");
        push_string(&mut out, &outcome.detail);
        out.push('}');
    }
    out.push_str("],\"final\":");
    push_string(&mut out, summary);
    out.push('}');
    out
}

fn push_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use stage::editor::ScriptStep;

    use super::{parse_script, preflight};
    use std::fs;

    /// 单测运行目录：只在本轮登记的目录里创建，结束时整目录删除。
    fn scratch(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("workspace")
            .join("tests")
            .join("stage")
            .join("P2")
            .join("r3-unit")
            .join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("创建单测目录");
        root
    }

    /// 写一份声明了外部缓冲与外部贴图的最小 glTF。
    fn sample_gltf(dir: &std::path::Path) -> PathBuf {
        let gltf = dir.join("sample.gltf");
        fs::write(
            &gltf,
            r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"geom.bin","byteLength":4}],"images":[{"uri":"tex.png"}]}"#,
        )
        .expect("写 glTF");
        fs::write(dir.join("geom.bin"), b"data").expect("写外部缓冲");
        fs::write(dir.join("tex.png"), b"png!").expect("写外部贴图");
        gltf
    }

    fn lines_for(gltf: &std::path::Path) -> Vec<stage::editor::ScriptLine> {
        let text = format!("asset table={}\n", gltf.display());
        parse_script(&text).expect("解析脚本")
    }

    #[test]
    fn a_report_pointing_at_an_external_buffer_is_rejected() {
        let dir = scratch("session-external-buffer");
        let gltf = sample_gltf(&dir);
        let report = dir.join("geom.bin");
        let error = preflight(&dir.join("script.txt"), &lines_for(&gltf), Some(&report))
            .expect_err("外部缓冲是输入，报告不得覆盖");
        let message = format!("{error:#}");
        assert!(message.contains("路径冲突"), "{message}");
        assert!(message.contains("外部资源"), "{message}");
        assert_eq!(fs::read(&report).unwrap(), b"data", "输入不得被改写");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_pointing_at_an_external_texture_is_rejected() {
        let dir = scratch("session-external-texture");
        let gltf = sample_gltf(&dir);
        let report = dir.join("tex.png");
        let error = preflight(&dir.join("script.txt"), &lines_for(&gltf), Some(&report))
            .expect_err("外部贴图是输入，报告不得覆盖");
        assert!(format!("{error:#}").contains("路径冲突"));
        assert_eq!(fs::read(&report).unwrap(), b"png!");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_hard_linked_to_an_external_buffer_is_rejected() {
        let dir = scratch("session-hard-link");
        let gltf = sample_gltf(&dir);
        let report = dir.join("report-link.bin");
        fs::hard_link(dir.join("geom.bin"), &report).expect("建硬链接");
        let error = preflight(&dir.join("script.txt"), &lines_for(&gltf), Some(&report))
            .expect_err("硬链接与输入同一文件身份");
        let message = format!("{error:#}");
        assert!(message.contains("文件身份相同"), "{message}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rejected_import_line_also_counts_as_an_input() {
        let dir = scratch("session-reject-import");
        let gltf = sample_gltf(&dir);
        let text = format!("!asset table={}\n", gltf.display());
        let lines = parse_script(&text).expect("解析脚本");
        assert!(matches!(
            lines[0].step,
            ScriptStep::ExpectRejectImport { .. }
        ));
        let report = dir.join("geom.bin");
        let error = preflight(&dir.join("script.txt"), &lines, Some(&report))
            .expect_err("必须被拒绝的导入行同样会解码资产");
        assert!(format!("{error:#}").contains("路径冲突"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fresh_report_path_passes() {
        let dir = scratch("session-normal-report");
        let gltf = sample_gltf(&dir);
        let report = dir.join("report.json");
        preflight(&dir.join("script.txt"), &lines_for(&gltf), Some(&report))
            .expect("全新报告路径应通过");
        assert!(!report.exists(), "预检不得创建任何文件");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_script_itself_stays_an_input() {
        let dir = scratch("session-script-input");
        let gltf = sample_gltf(&dir);
        let script = dir.join("script.txt");
        fs::write(&script, "snapshot\n").expect("写脚本");
        let error =
            preflight(&script, &lines_for(&gltf), Some(&script)).expect_err("报告不得覆盖脚本");
        assert!(format!("{error:#}").contains("路径冲突"));
        let _ = fs::remove_dir_all(&dir);
    }
}

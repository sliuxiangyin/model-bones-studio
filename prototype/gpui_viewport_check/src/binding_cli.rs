//! Shared startup options for interactive rendering, reload, and headless checks.
use crate::loader::{self, BindingMode};
use anyhow::{Result, bail, ensure};
use std::path::PathBuf;

fn option(args: &mut Vec<String>, key: &str) -> Result<Option<String>> {
    let Some(i) = args.iter().position(|s| s == key) else {
        return Ok(None);
    };
    let value = args
        .get(i + 1)
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .ok_or_else(|| anyhow::anyhow!("{key} 需要参数"))?
        .clone();
    args.drain(i..=i + 1);
    ensure!(!args.iter().any(|s| s == key), "{key} 重复指定");
    Ok(Some(value))
}

fn parse(args: &mut Vec<String>, default_template: Option<PathBuf>) -> Result<BindingMode> {
    let mode = option(args, "--binding")?;
    let template = option(args, "--smplx-template")?.map(PathBuf::from);
    match mode.as_deref().unwrap_or("auto") {
        "auto" => Ok(BindingMode::Auto {
            template: template.or(default_template),
        }),
        "smplx" => Ok(BindingMode::Smplx(
            template
                .or(default_template)
                .ok_or_else(|| anyhow::anyhow!("smplx 需要 --smplx-template 指定模板"))?,
        )),
        "adaptive" | "original" if template.is_some() => {
            bail!("仅 auto 和 smplx 可使用 --smplx-template")
        }
        "adaptive" => Ok(BindingMode::Adaptive),
        "original" => Ok(BindingMode::Original),
        other => bail!("未知绑定模式 {other}，可选 auto、original、smplx、adaptive"),
    }
}

fn local_template() -> Option<PathBuf> {
    crate::runtime::resource("assets/smplx/neutral.smplx.json").ok()
}

/// No report files or annotation writes. A failed quality check is observable
/// by automation even when the model was parsed successfully.
pub(super) fn configure(args: &mut Vec<String>) -> Result<bool> {
    let template = local_template();
    loader::configure_binding(parse(args, template)?)?;
    if !args.iter().any(|s| s == "--check-binding") {
        return Ok(false);
    }
    let model = loader::load_glb(&crate::runtime::model_path()?)?;
    if let Some(map) = &model.regions {
        println!(
            "Regions: {} · BodyPix votes {}/{}",
            if map.bodypix {
                "BodyPix + geometry"
            } else {
                "geometry"
            },
            map.supported,
            map.labels.len()
        );
    }
    let bind = crate::pose::RigBind::build(&model.skeleton);
    let (_, report, ok) =
        crate::pipeline::evaluate_skinning(&model.weights, &model.body_mesh, &model.skeleton);
    let (_, poses, text) = crate::pose::run_probes(&bind, &model.body_mesh, &model.weights);
    println!("{report}\n{text}");
    for check in poses.checks.iter().filter(|check| !check.passed) {
        eprintln!("[FAIL] {} — {}", check.label, check.detail);
    }
    ensure!(ok && poses.passed(), "蒙皮或动作检查未通过");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }
    #[test]
    #[ignore = "requires local neutral template and GLB"]
    fn auto_discovers_real_template() -> Result<()> {
        let path = crate::runtime::resource("assets/characters/role-1_export.glb")?;
        let mode = parse(&mut Vec::new(), local_template())?;
        let model = loader::load_glb_with_binding(&path, &mode)?;
        assert_eq!(model.weights.solver, "smplx-transfer");
        Ok(())
    }

    #[test]
    fn template_discovery_respects_manual_modes() {
        let local = Some(PathBuf::from("local.json"));
        let select = |s| parse(&mut args(s), local.clone()).unwrap();
        assert_eq!(
            select(""),
            BindingMode::Auto {
                template: local.clone()
            }
        );
        assert_eq!(
            select("--binding smplx"),
            BindingMode::Smplx("local.json".into())
        );
        assert_eq!(
            select("--binding smplx --smplx-template explicit"),
            BindingMode::Smplx("explicit".into())
        );
        assert_eq!(select("--binding adaptive"), BindingMode::Adaptive);
        assert_eq!(select("--binding original"), BindingMode::Original);
    }

    #[test]
    fn strict_options_preserve_other_arguments() {
        let mut a = args("--input test.glb --smplx-template t --binding smplx --check-binding");
        assert_eq!(parse(&mut a, None).unwrap(), BindingMode::Smplx("t".into()));
        assert_eq!(a, args("--input test.glb --check-binding"));
        for bad in [
            "--binding smplx",
            "--binding --check",
            "--binding xx",
            "--binding adaptive --smplx-template t",
            "--binding auto --binding original",
        ] {
            assert!(parse(&mut args(bad), None).is_err(), "{bad}");
        }
    }
}

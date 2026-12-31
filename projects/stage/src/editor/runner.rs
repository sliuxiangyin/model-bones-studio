//! 脚本执行器：按行执行命令与断言，逐行记录结果。
//!
//! 执行器不吞掉错误：被拒绝的命令、失败的断言都如实记录，
//! 是否算整份脚本失败由调用方按 `ok` 汇总。

use std::{path::Path, sync::Arc};

use anyhow::Result;
use glam::{EulerRot, Quat, Vec3};

use crate::{
    asset::AssetData,
    camera::OutputAspect,
    environment::{DaylightEval, LocalTimeSample},
    scene::{AssetId, InstanceId, SceneSnapshot},
};

use super::{
    command::Command,
    script::{ScriptLine, ScriptStep},
    session::EditorSession,
};

/// 一行脚本的执行结果。
#[derive(Debug, Clone, PartialEq)]
pub struct StepOutcome {
    pub line: usize,
    pub source: String,
    pub ok: bool,
    pub detail: String,
}

/// 资产解码回调：宿主提供，编辑层不做文件读写。
pub type AssetLoader<'a> = &'a mut dyn FnMut(&Path) -> Result<Arc<AssetData>>;

/// 场景文件命令宿主：打开、保存与重新关联由入口装配实现，编辑层不直接读盘。
pub trait ScriptHost {
    fn open_scene(
        &mut self,
        session: &mut EditorSession,
        path: &Path,
        loader: AssetLoader<'_>,
    ) -> Result<String>;
    fn save_scene(&mut self, session: &mut EditorSession, path: Option<&Path>) -> Result<String>;
    fn relink_asset(
        &mut self,
        session: &mut EditorSession,
        id: &AssetId,
        path: &Path,
        loader: AssetLoader<'_>,
    ) -> Result<String>;
}

/// 未接入存储的宿主：遇到场景文件命令直接报错。
pub struct UnsupportedHost;

impl ScriptHost for UnsupportedHost {
    fn open_scene(
        &mut self,
        _session: &mut EditorSession,
        _path: &Path,
        _loader: AssetLoader<'_>,
    ) -> Result<String> {
        anyhow::bail!("当前脚本宿主不支持场景文件命令 open")
    }

    fn save_scene(&mut self, _session: &mut EditorSession, _path: Option<&Path>) -> Result<String> {
        anyhow::bail!("当前脚本宿主不支持场景文件命令 save")
    }

    fn relink_asset(
        &mut self,
        _session: &mut EditorSession,
        _id: &AssetId,
        _path: &Path,
        _loader: AssetLoader<'_>,
    ) -> Result<String> {
        anyhow::bail!("当前脚本宿主不支持场景文件命令 relink")
    }
}

/// 依次执行脚本。`viewport` 是拾取用的视口像素尺寸。
pub fn run_script(
    session: &mut EditorSession,
    lines: &[ScriptLine],
    loader: AssetLoader<'_>,
    viewport: (u32, u32),
) -> Vec<StepOutcome> {
    let mut host = UnsupportedHost;
    run_script_with_host(session, lines, loader, viewport, &mut host)
}

/// 带场景文件宿主的脚本执行：入口装配与界面共用。
pub fn run_script_with_host(
    session: &mut EditorSession,
    lines: &[ScriptLine],
    loader: AssetLoader<'_>,
    viewport: (u32, u32),
    host: &mut dyn ScriptHost,
) -> Vec<StepOutcome> {
    let mut outcomes = Vec::with_capacity(lines.len());
    for entry in lines {
        let detail = run_step(session, &entry.step, loader, viewport, host);
        let (ok, detail) = match detail {
            Ok(text) => (true, text),
            Err(error) => (false, format!("{error:#}")),
        };
        outcomes.push(StepOutcome {
            line: entry.line,
            source: entry.source.clone(),
            ok,
            detail,
        });
    }
    outcomes
}

fn run_step(
    session: &mut EditorSession,
    step: &ScriptStep,
    loader: AssetLoader<'_>,
    viewport: (u32, u32),
    host: &mut dyn ScriptHost,
) -> Result<String> {
    match step {
        ScriptStep::ImportAsset { id, path } => {
            let data = loader(path)?;
            let effect = session.apply(Command::ImportAsset {
                id: id.clone(),
                path: Some(path.clone()),
                data,
            })?;
            Ok(format!("已导入资产 {}{}", id.as_str(), effect_text(effect)))
        }
        ScriptStep::ExpectRejectImport { id, path } => {
            let data = loader(path)?;
            match session.apply(Command::ImportAsset {
                id: id.clone(),
                path: Some(path.clone()),
                data,
            }) {
                Ok(_) => anyhow::bail!("导入资产 {} 本应被拒绝却执行成功", id.as_str()),
                Err(error) => Ok(format!("已按预期拒绝：{error:#}")),
            }
        }
        ScriptStep::OpenScene { path } => host.open_scene(session, path, loader),
        ScriptStep::ExpectRejectOpen { path } => match host.open_scene(session, path, loader) {
            Ok(_) => anyhow::bail!("打开场景 {} 本应被拒绝却执行成功", path.display()),
            Err(error) => Ok(format!("已按预期拒绝：{error:#}")),
        },
        ScriptStep::SaveScene { path } => host.save_scene(session, path.as_deref()),
        ScriptStep::ExpectRejectSave { path } => match host.save_scene(session, path.as_deref()) {
            Ok(_) => anyhow::bail!("保存场景本应被拒绝却执行成功"),
            Err(error) => Ok(format!("已按预期拒绝：{error:#}")),
        },
        ScriptStep::RelinkAsset { id, path } => host.relink_asset(session, id, path, loader),
        ScriptStep::ExpectRejectRelink { id, path } => {
            match host.relink_asset(session, id, path, loader) {
                Ok(_) => anyhow::bail!("重新关联资产 {} 本应被拒绝却执行成功", id.as_str()),
                Err(error) => Ok(format!("已按预期拒绝：{error:#}")),
            }
        }
        ScriptStep::Command(command) => {
            let is_probe = matches!(command, Command::ViewProbeCameraPath { .. });
            let effect = session.apply(command.clone())?;
            let extra = if is_probe {
                format!(
                    "：{}",
                    session
                        .last_camera_route()
                        .map(|route| route.summary())
                        .unwrap_or_else(|| "无路径报告".to_string())
                )
            } else {
                String::new()
            };
            Ok(format!(
                "已执行「{}」{}{}",
                command.name(),
                effect_text(effect),
                extra
            ))
        }
        ScriptStep::ExpectReject(command) => match session.apply(command.clone()) {
            Ok(_) => anyhow::bail!("命令「{}」本应被拒绝却执行成功", command.name()),
            Err(error) => Ok(format!("已按预期拒绝：{error:#}")),
        },
        ScriptStep::SetMode(mode) => {
            session.set_mode(*mode);
            Ok(format!("已切换到{}", mode.label()))
        }
        ScriptStep::Pick { x, y } => {
            let hit = session.pick(*x, *y, viewport.0 as f32, viewport.1 as f32)?;
            match hit {
                Some(hit) => {
                    session.apply(Command::Select {
                        ids: vec![hit.instance.clone()],
                    })?;
                    Ok(format!(
                        "命中 {}，距离 {:.4}",
                        hit.instance.as_str(),
                        hit.distance
                    ))
                }
                None => {
                    session.apply(Command::ClearSelection)?;
                    Ok("未命中任何可见表面，已取消选择".to_string())
                }
            }
        }
        ScriptStep::AssertSnapSupported(supported) => {
            let report = session
                .last_snap()
                .ok_or_else(|| anyhow::anyhow!("尚未执行贴合，无法断言支撑状态"))?;
            anyhow::ensure!(
                report.supported == *supported,
                "最近一次贴合 supported 应为 {supported}，实际 {}（{}）",
                report.supported,
                report.summary()
            );
            Ok(format!("贴合支撑状态相符：{}", report.summary()))
        }
        ScriptStep::AssertSnapSurface(expected) => {
            let report = session
                .last_snap()
                .ok_or_else(|| anyhow::anyhow!("尚未执行贴合，无法断言支撑来源"))?;
            let actual = report
                .support
                .as_ref()
                .map(|surface| surface.instance.as_str().to_string());
            anyhow::ensure!(
                actual == *expected,
                "最近一次贴合的支撑实例应为 {expected:?}，实际 {actual:?}（{}）",
                report.summary()
            );
            Ok(format!("贴合支撑来源相符：{actual:?}"))
        }
        ScriptStep::AssertSnapGap {
            expected,
            tolerance,
        } => {
            anyhow::ensure!(
                tolerance.is_finite() && *tolerance >= 0.0,
                "贴合距离容差必须是非负有限值"
            );
            let report = session
                .last_snap()
                .ok_or_else(|| anyhow::anyhow!("尚未执行贴合，无法断言有符号距离"))?;
            let actual = report
                .signed_distance_after
                .ok_or_else(|| anyhow::anyhow!("最近一次贴合无支撑面，无法断言有符号距离"))?;
            let delta = (actual - *expected).abs();
            anyhow::ensure!(
                delta <= *tolerance,
                "贴合后有符号距离应为 {expected}±{tolerance}，实际 {actual}（差 {delta}）"
            );
            Ok(format!(
                "贴合有符号距离相符：{actual:.9}（容差 {tolerance}）"
            ))
        }
        ScriptStep::AssertCameraRoute(expected) => {
            let route = session
                .last_camera_route()
                .ok_or_else(|| anyhow::anyhow!("尚未执行机位路径查询或切换"))?;
            anyhow::ensure!(
                route.status == *expected,
                "机位路径状态应为 {:?}，实际 {:?}（{}）",
                expected,
                route.status,
                route.summary()
            );
            Ok(format!("机位路径状态相符：{}", route.summary()))
        }
        ScriptStep::AssertCameraRouteWitness(expected) => {
            let route = session
                .last_camera_route()
                .ok_or_else(|| anyhow::anyhow!("尚未执行机位路径查询或切换"))?;
            let actual = route
                .witness
                .as_ref()
                .map(|witness| witness.instance.as_str().to_string());
            anyhow::ensure!(
                actual == *expected,
                "机位路径见证实例应为 {expected:?}，实际 {actual:?}（{}）",
                route.summary()
            );
            Ok(format!("机位路径见证相符：{actual:?}"))
        }
        ScriptStep::AssertCameraRouteKind(expected) => {
            let route = session
                .last_camera_route()
                .ok_or_else(|| anyhow::anyhow!("尚未执行机位路径查询或切换"))?;
            let actual = route.certainty();
            anyhow::ensure!(
                actual == *expected,
                "机位路径判定应为 {expected:?}，实际 {actual:?}（{}）",
                route.summary()
            );
            let label = actual.map(|kind| kind.as_str()).unwrap_or("none");
            Ok(format!("机位路径判定相符：{label}"))
        }
        ScriptStep::AssertHistory { undo, redo } => {
            let history = session.history();
            let (actual_undo, actual_redo) = (history.undo_len(), history.redo_len());
            anyhow::ensure!(
                actual_undo == *undo && actual_redo == *redo,
                "历史条数应为 撤销 {undo} / 重做 {redo}，实际 {actual_undo} / {actual_redo}"
            );
            Ok(format!(
                "历史条数相符：撤销 {actual_undo} / 重做 {actual_redo}"
            ))
        }
        ScriptStep::AssertSelection(expected) => {
            let actual: Vec<&str> = session.selection().iter().map(InstanceId::as_str).collect();
            let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
            anyhow::ensure!(actual == expected, "选择应为 {expected:?}，实际 {actual:?}");
            Ok(format!("选择相符：{actual:?}"))
        }
        ScriptStep::AssertCount(expected) => {
            let actual = session.scene().instance_count();
            anyhow::ensure!(actual == *expected, "实例数应为 {expected}，实际 {actual}");
            Ok(format!("实例数相符：{actual}"))
        }
        ScriptStep::AssertOrder(expected) => {
            let actual: Vec<String> = session
                .scene()
                .instance_order()
                .iter()
                .map(|id| id.as_str().to_string())
                .collect();
            anyhow::ensure!(
                actual == *expected,
                "对象顺序应为 {expected:?}，实际 {actual:?}"
            );
            Ok(format!("对象顺序相符：{}", actual.join(",")))
        }
        ScriptStep::AssertAssetMissing { id, missing } => {
            let asset_id = AssetId::new(id.clone())?;
            let entry = session
                .asset(&asset_id)
                .ok_or_else(|| anyhow::anyhow!("资产 {id} 未登记"))?;
            let actual = entry.missing.is_some();
            anyhow::ensure!(
                actual == *missing,
                "资产 {id} 的缺失占位状态应为 {missing}，实际 {actual}（{}）",
                entry.missing.as_deref().unwrap_or("正常加载")
            );
            Ok(format!("资产 {id} 缺失占位状态相符：{actual}"))
        }
        ScriptStep::AssertAssetPath { id, path } => {
            let asset_id = AssetId::new(id.clone())?;
            let entry = session
                .asset(&asset_id)
                .ok_or_else(|| anyhow::anyhow!("资产 {id} 未登记"))?;
            let actual = entry
                .relative_path
                .as_deref()
                .map(path_slash)
                .or_else(|| entry.path.as_deref().map(|p| p.display().to_string()))
                .unwrap_or_default();
            anyhow::ensure!(
                actual == *path,
                "资产 {id} 的路径应为 {path}，实际 {actual}"
            );
            Ok(format!("资产 {id} 的路径相符：{actual}"))
        }
        ScriptStep::AssertTranslation { id, position } => {
            let snapshot = session.snapshot()?;
            let entry = find(&snapshot, id)?;
            let actual = entry.world.w_axis.truncate();
            let expected = Vec3::from_array(*position);
            let delta = (actual - expected).abs().max_element();
            anyhow::ensure!(
                delta <= 1e-5,
                "实例 {id} 的世界原点应为 {expected:?}，实际 {actual:?}，最大分量差 {delta}"
            );
            Ok(format!("世界原点相符：{actual:?}"))
        }
        ScriptStep::AssertTransform {
            id,
            translation,
            rotation_degrees,
            scale,
        } => {
            let instance_id = InstanceId::new(id.clone())?;
            let actual = session
                .scene()
                .instance(&instance_id)
                .ok_or_else(|| anyhow::anyhow!("场景里没有实例 {id}"))?
                .transform;
            let delta_translation = (actual.translation - Vec3::from_array(*translation))
                .abs()
                .max_element();
            let delta_scale = (actual.scale - Vec3::from_array(*scale))
                .abs()
                .max_element();
            let expected_rotation = Quat::from_euler(
                EulerRot::XYZ,
                rotation_degrees[0].to_radians(),
                rotation_degrees[1].to_radians(),
                rotation_degrees[2].to_radians(),
            );
            let delta_rotation = rotation_delta_degrees(actual.rotation, expected_rotation);
            anyhow::ensure!(
                delta_translation <= 1e-5 && delta_scale <= 1e-5 && delta_rotation <= 1e-3,
                "实例 {id} 的局部变换应为 平移 {translation:?} / 旋转 {rotation_degrees:?}° / 缩放 {scale:?}，\
                 实际 平移 {:?} / 旋转 {:?} / 缩放 {:?}（平移差 {delta_translation}、缩放差 {delta_scale}、角度差 {delta_rotation}°）",
                actual.translation,
                actual.rotation,
                actual.scale
            );
            Ok(format!(
                "局部变换相符：平移 {:?} 旋转 {:?} 缩放 {:?}",
                actual.translation, actual.rotation, actual.scale
            ))
        }
        ScriptStep::AssertVisible { id, visible } => {
            let snapshot = session.snapshot()?;
            let entry = find(&snapshot, id)?;
            anyhow::ensure!(
                entry.visible == *visible,
                "实例 {id} 的有效可见性应为 {visible}，实际 {}",
                entry.visible
            );
            Ok(format!("有效可见性相符：{}", entry.visible))
        }
        ScriptStep::AssertLocked { id, locked } => {
            let instance_id = InstanceId::new(id.clone())?;
            let actual = session.scene().effective_locked(&instance_id);
            anyhow::ensure!(
                actual == *locked,
                "实例 {id} 的有效锁定应为 {locked}，实际 {actual}"
            );
            Ok(format!("有效锁定相符：{actual}"))
        }
        ScriptStep::CaptureBaseline(name) => {
            session.capture_baseline(name)?;
            Ok(format!("已保存完整快照基线 {name}"))
        }
        ScriptStep::AssertBaseline(name) => session.assert_baseline(name),
        ScriptStep::CameraSave {
            id,
            target,
            transition_secs,
            fov,
            near,
            far,
            update,
            expect_reject,
        } => {
            let aspect = session
                .output_aspect()
                .unwrap_or(OutputAspect::Landscape16x9);
            let target = target
                .clone()
                .or_else(|| session.target_object().map(str::to_string));
            let mut preset =
                session.capture_camera_preset(id.clone(), aspect, *transition_secs, target);
            if let Some(fov) = fov {
                preset.fov_y = *fov;
            }
            if let (Some(near), Some(far)) = (near, far) {
                preset.near = Some(*near);
                preset.far = Some(*far);
            }
            let command = if *update {
                Command::SetCamera { preset }
            } else {
                Command::AddCamera { preset }
            };
            let result = session.apply(command);
            match (*expect_reject, result) {
                (false, Ok(effect)) => Ok(format!(
                    "已执行「{}」{}",
                    if *update {
                        "更新机位"
                    } else {
                        "新增机位"
                    },
                    effect_text(effect)
                )),
                (false, Err(error)) => Err(error),
                (true, Ok(_)) => anyhow::bail!("机位 {} 的保存/更新本应被拒绝却执行成功", id),
                (true, Err(error)) => Ok(format!("已按预期拒绝：{error:#}")),
            }
        }
        ScriptStep::CameraMatrix => {
            let camera = session.camera();
            let rotation = camera.orientation();
            Ok(format!(
                "位置=({:.6},{:.6},{:.6}) 目标=({:.6},{:.6},{:.6}) fov={:.6} near={:.6} far={:.6} aspect={:.6} 朝向=({:.6},{:.6},{:.6},{:.6}) view={} projection={}",
                camera.position.x,
                camera.position.y,
                camera.position.z,
                camera.target.x,
                camera.target.y,
                camera.target.z,
                camera.fov_y_degrees,
                camera.near,
                camera.far,
                camera.aspect,
                rotation.x,
                rotation.y,
                rotation.z,
                rotation.w,
                format_matrix(camera.view()),
                format_matrix(camera.projection()),
            ))
        }
        ScriptStep::AssertCameraCount(expected) => {
            let actual = session.camera_presets().len();
            anyhow::ensure!(
                actual == *expected,
                "机位数量应为 {expected}，实际 {actual}"
            );
            Ok(format!("机位数量相符：{actual}"))
        }
        ScriptStep::AssertActiveCamera(expected) => {
            let actual = session.active_camera().map(str::to_string);
            anyhow::ensure!(
                actual == *expected,
                "活动机位应为 {expected:?}，实际 {actual:?}"
            );
            Ok(format!(
                "活动机位相符：{}",
                actual.as_deref().unwrap_or("无")
            ))
        }
        ScriptStep::AssertDefaultCamera(expected) => {
            let actual = session.default_camera_id();
            anyhow::ensure!(
                actual == *expected,
                "默认机位应为 {expected:?}，实际 {actual:?}"
            );
            Ok(format!(
                "默认机位相符：{}",
                actual.as_deref().unwrap_or("无")
            ))
        }
        ScriptStep::AssertCameraTarget(expected) => {
            let actual = session.target_object().map(str::to_string);
            anyhow::ensure!(
                actual == *expected,
                "目标引用应为 {expected:?}，实际 {actual:?}"
            );
            Ok(format!(
                "机位目标引用相符：{}",
                actual.as_deref().unwrap_or("无")
            ))
        }
        ScriptStep::AssertObserveMode(expected) => {
            let actual = session.observe_mode();
            anyhow::ensure!(
                actual == *expected,
                "观察模式应为 {}，实际 {}",
                expected.label(),
                actual.label()
            );
            Ok(format!("观察模式相符：{}", actual.label()))
        }
        ScriptStep::AssertOutputAspect(expected) => {
            let actual = session.output_aspect();
            anyhow::ensure!(
                actual == *expected,
                "输出画幅应为 {:?}，实际 {:?}",
                expected.map(|aspect| aspect.as_str()),
                actual.map(|aspect| aspect.as_str())
            );
            Ok(format!(
                "输出画幅相符：{}",
                actual.map_or("window", |aspect| aspect.as_str())
            ))
        }
        ScriptStep::AssertCameraWarning(expected) => {
            let warning = session.camera_warning();
            let actual = warning.is_some();
            anyhow::ensure!(
                actual == *expected,
                "机位提示存在应为 {expected}，实际 {:?}",
                warning
            );
            Ok(format!("机位提示相符：{}", warning.unwrap_or("无")))
        }
        ScriptStep::AssertCamera {
            position,
            target,
            fov,
            tolerance,
        } => {
            let camera = session.camera();
            let expected_position = Vec3::from_array(*position);
            let expected_target = Vec3::from_array(*target);
            let position_delta = (camera.position - expected_position).abs().max_element();
            let target_delta = (camera.target - expected_target).abs().max_element();
            let fov_delta = (camera.fov_y_degrees - *fov).abs();
            anyhow::ensure!(
                position_delta <= *tolerance
                    && target_delta <= *tolerance
                    && fov_delta <= *tolerance,
                "相机应为 位置 {expected_position:?} 目标 {expected_target:?} fov {fov}，实际 位置 {:?} 目标 {:?} fov {}（位置差 {position_delta}、目标差 {target_delta}、FOV 差 {fov_delta}，容差 {tolerance}）",
                camera.position,
                camera.target,
                camera.fov_y_degrees
            );
            Ok(format!(
                "相机数值相符：位置 {:?} 目标 {:?} fov {:.4}",
                camera.position, camera.target, camera.fov_y_degrees
            ))
        }
        ScriptStep::HostTime(sample) => {
            let changed = session.set_host_time_sample(*sample)?;
            Ok(format!(
                "宿主时间样本：{}（{}）",
                sample.format(),
                if changed {
                    "变化，触发重绘"
                } else {
                    "未变化"
                }
            ))
        }
        ScriptStep::DaylightReport => {
            let config = session.lighting_config();
            let environment = config
                .environment
                .ok_or_else(|| anyhow::anyhow!("环境配置未解释，无法输出自动昼夜报告"))?;
            let source = session.effective_time_source().label();
            let time = session
                .effective_time_sample()
                .map(|sample| sample.format())
                .unwrap_or_else(|| "无".to_string());
            match environment.daylight {
                Some(daylight) if daylight.enabled => match session.effective_time_sample() {
                    Some(sample) => Ok(DaylightEval::evaluate(daylight.preset, &sample).summary()),
                    None => Ok(format!(
                        "自动=开 预设={} 时源={source} 时间={time}（等待宿主时间采样）",
                        daylight.preset.as_str()
                    )),
                },
                Some(daylight) => Ok(format!(
                    "自动=关 预设={} 时源={source} 时间={time}（手动光照）",
                    daylight.preset.as_str()
                )),
                None => Ok(format!("自动=未配置 时源={source} 时间={time}（手动光照）")),
            }
        }
        ScriptStep::AssertFixedTime(expected) => {
            let actual = session.fixed_time_sample();
            anyhow::ensure!(
                actual == *expected,
                "固定时刻应为 {}，实际 {}",
                format_optional_time(*expected),
                format_optional_time(actual)
            );
            Ok(format!("固定时刻相符：{}", format_optional_time(actual)))
        }
        ScriptStep::AssertHostTime(expected) => {
            let actual = session.host_time_sample();
            anyhow::ensure!(
                actual == Some(*expected),
                "宿主时间应为 {}，实际 {}",
                expected.format(),
                format_optional_time(actual)
            );
            Ok(format!("宿主时间相符：{}", expected.format()))
        }
        ScriptStep::AssertEffectiveTime(expected) => {
            let actual = session.effective_time_sample();
            anyhow::ensure!(
                actual == *expected,
                "有效时间应为 {}（时源 {}），实际 {}（时源 {}）",
                format_optional_time(*expected),
                expected.map_or("未采样", |_| "给定"),
                format_optional_time(actual),
                session.effective_time_source().label()
            );
            Ok(format!(
                "有效时间相符：{}（时源 {}）",
                format_optional_time(actual),
                session.effective_time_source().label()
            ))
        }
        ScriptStep::AssertDaylightEnabled(expected) => {
            let config = session.lighting_config();
            let environment = config
                .environment
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("环境配置未解释，无法断言自动昼夜开关"))?;
            let actual = environment
                .daylight
                .is_some_and(|daylight| daylight.enabled);
            anyhow::ensure!(
                actual == *expected,
                "自动昼夜开关应为 {expected}，实际 {actual}（{}）",
                environment
                    .daylight
                    .map_or("未配置", |daylight| daylight.preset.as_str())
            );
            Ok(format!(
                "自动昼夜开关相符：{actual}（{}）",
                environment
                    .daylight
                    .map_or("未配置", |daylight| daylight.preset.as_str())
            ))
        }
        ScriptStep::AssertDaylightIntensity {
            expected,
            tolerance,
        } => {
            anyhow::ensure!(
                tolerance.is_finite() && *tolerance >= 0.0,
                "强度容差必须是非负有限值"
            );
            let eval = require_daylight_eval(session)?;
            let delta = (eval.intensity - *expected).abs();
            anyhow::ensure!(
                delta <= *tolerance,
                "自动昼夜强度应为 {expected}±{tolerance}，实际 {}（差 {delta}）：{}",
                eval.intensity,
                eval.summary()
            );
            Ok(format!(
                "自动昼夜强度相符：{:.6}（差 {delta:.6}，容差 {tolerance}）",
                eval.intensity
            ))
        }
        ScriptStep::AssertDaylightKelvin {
            expected,
            tolerance,
        } => {
            anyhow::ensure!(
                tolerance.is_finite() && *tolerance >= 0.0,
                "色温容差必须是非负有限值"
            );
            let eval = require_daylight_eval(session)?;
            let delta = (eval.kelvin - *expected).abs();
            anyhow::ensure!(
                delta <= *tolerance,
                "自动昼夜色温应为 {expected}±{tolerance}，实际 {}（差 {delta}）：{}",
                eval.kelvin,
                eval.summary()
            );
            Ok(format!(
                "自动昼夜色温相符：{:.1}K（差 {delta:.3}，容差 {tolerance}）",
                eval.kelvin
            ))
        }
        ScriptStep::AssertDaylightDirection {
            expected,
            tolerance,
        } => {
            anyhow::ensure!(
                tolerance.is_finite() && *tolerance >= 0.0,
                "方向容差必须是非负有限值"
            );
            let eval = require_daylight_eval(session)?;
            let delta = (0..3)
                .map(|index| (eval.direction[index] - expected[index]).abs())
                .fold(0.0f32, f32::max);
            anyhow::ensure!(
                delta <= *tolerance,
                "自动昼夜方向应为 {expected:?}±{tolerance}，实际 {:?}（最大差 {delta}）：{}",
                eval.direction,
                eval.summary()
            );
            Ok(format!(
                "自动昼夜方向相符：({:.4},{:.4},{:.4})（最大差 {delta:.6}，容差 {tolerance}）",
                eval.direction[0], eval.direction[1], eval.direction[2]
            ))
        }
        ScriptStep::Snapshot => Ok(state_summary(session)),
        ScriptStep::Note(text) => Ok(text.clone()),
    }
}

fn format_optional_time(sample: Option<LocalTimeSample>) -> String {
    sample.map_or_else(|| "无".to_string(), |value| value.format())
}

fn require_daylight_eval(session: &EditorSession) -> Result<DaylightEval> {
    let config = session.lighting_config();
    let environment = config
        .environment
        .ok_or_else(|| anyhow::anyhow!("环境配置未解释，无法求值自动昼夜"))?;
    let daylight = environment
        .daylight
        .ok_or_else(|| anyhow::anyhow!("环境未配置自动昼夜（daylight）"))?;
    anyhow::ensure!(
        daylight.enabled,
        "自动昼夜未开启（预设 {}）",
        daylight.preset.as_str()
    );
    let sample = session.effective_time_sample().ok_or_else(|| {
        anyhow::anyhow!("尚无有效时间样本（请先注入 host-time 或设置 fixed-time）")
    })?;
    Ok(DaylightEval::evaluate(daylight.preset, &sample))
}

fn format_matrix(matrix: glam::Mat4) -> String {
    let values = matrix.to_cols_array();
    let text = values
        .iter()
        .map(|value| format!("{value:.7}"))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{text}]")
}

/// 两个单位四元数之间的夹角（度）。用 atan2 形式，接近单位元时数值稳定。
fn rotation_delta_degrees(a: Quat, b: Quat) -> f32 {
    let delta = a * b.inverse();
    let vector = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z).sqrt();
    2.0 * vector.atan2(delta.w.abs()).to_degrees()
}

fn find<'a>(snapshot: &'a SceneSnapshot, id: &str) -> Result<&'a crate::scene::InstanceSnapshot> {
    snapshot
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == id)
        .ok_or_else(|| anyhow::anyhow!("快照里没有实例 {id}"))
}

fn effect_text(effect: super::session::CommandEffect) -> String {
    match (effect.model_changed, effect.history_pushed) {
        (true, true) => "（模型已改动，记一条历史）".to_string(),
        (true, false) => "（模型或镜头已改动，不记历史）".to_string(),
        (false, false) => "（无模型改动）".to_string(),
        (false, true) => "（记一条历史）".to_string(),
    }
}

/// 一行状态摘要：模式、选择、历史、镜头、实例世界原点与文档资产信息。
pub fn state_summary(session: &EditorSession) -> String {
    let snapshot = match session.snapshot() {
        Ok(snapshot) => snapshot,
        Err(error) => return format!("快照失败：{error:#}"),
    };
    let selection: Vec<&str> = session.selection().iter().map(InstanceId::as_str).collect();
    let instances: Vec<String> = snapshot
        .instances
        .iter()
        .map(|entry| {
            format!(
                "{}[{}] origin=({:.4},{:.4},{:.4}) visible={} locked={}",
                entry.id.as_str(),
                entry.asset.as_ref().map_or("-", |asset| asset.as_str()),
                entry.world.w_axis.x,
                entry.world.w_axis.y,
                entry.world.w_axis.z,
                entry.visible,
                entry.locked
            )
        })
        .collect();
    let document = session
        .document_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "无".to_string());
    let assets = asset_summary(session);
    let order: Vec<&str> = session
        .scene()
        .instance_order()
        .iter()
        .map(InstanceId::as_str)
        .collect();
    let camera = session.camera();
    let rotation = camera.orientation();
    let active_camera = session.active_camera().unwrap_or("无");
    let default_camera = session
        .default_camera_id()
        .unwrap_or_else(|| "无".to_string());
    let output_aspect = session
        .output_aspect()
        .map_or("window", |aspect| aspect.as_str());
    let transition = match session.transition_target() {
        Some(id) => format!(
            "{id}@{:.0}%",
            session.transition_progress().unwrap_or(0.0) * 100.0
        ),
        None => "无".to_string(),
    };
    let target_reference = session.target_object().unwrap_or("无");
    let warning = session.camera_warning().unwrap_or("无");
    let snap = session
        .last_snap()
        .map(|report| report.summary())
        .unwrap_or_else(|| "无".to_string());
    let route = session
        .last_camera_route()
        .map(|report| report.summary())
        .unwrap_or_else(|| "无".to_string());
    let config = session.lighting_config();
    let daylight_state = match config.environment.as_ref() {
        None => "未解释".to_string(),
        Some(environment) => match environment.daylight {
            Some(daylight) => format!(
                "{}({})",
                if daylight.enabled { "开" } else { "关" },
                daylight.preset.as_str()
            ),
            None => "关".to_string(),
        },
    };
    let time_source = session.effective_time_source().label();
    let effective_time = format_optional_time(session.effective_time_sample());
    format!(
        "模式={} 选择={selection:?} 历史=撤销{}/重做{} 空间版本={} 镜头=({:.3},{:.3},{:.3})->({:.3},{:.3},{:.3}) fov={:.3} 近裁面={:.4} 远裁面={:.4} 朝向=({:.4},{:.4},{:.4},{:.4}) 观察={} 活动机位={} 默认机位={} 输出画幅={} 过渡={} 目标引用={} 机位提示={} 贴合={} 镜头路径={} 实例=[{}] 文档={} 资产=[{}] 对象顺序=[{}] 计时={time_source} 时间={effective_time} 自动={daylight_state}",
        session.mode().label(),
        session.history().undo_len(),
        session.history().redo_len(),
        session.spatial_revision(),
        camera.position.x,
        camera.position.y,
        camera.position.z,
        camera.target.x,
        camera.target.y,
        camera.target.z,
        camera.fov_y_degrees,
        camera.near,
        camera.far,
        rotation.x,
        rotation.y,
        rotation.z,
        rotation.w,
        session.observe_mode().as_str(),
        active_camera,
        default_camera,
        output_aspect,
        transition,
        target_reference,
        warning,
        snap,
        route,
        instances.join("；"),
        document,
        assets.join("；"),
        order.join(",")
    )
}

fn asset_summary(session: &EditorSession) -> Vec<String> {
    session
        .scene()
        .asset_order()
        .iter()
        .map(|id| match session.asset(id) {
            Some(entry) => {
                let path = entry
                    .relative_path
                    .as_deref()
                    .or(entry.path.as_deref())
                    .map(path_slash)
                    .unwrap_or_default();
                if entry.missing.is_some() {
                    format!("{}=missing:{path}", id.as_str())
                } else {
                    format!("{}={path}", id.as_str())
                }
            }
            None => format!("{}=unregistered", id.as_str()),
        })
        .collect()
}

fn path_slash(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

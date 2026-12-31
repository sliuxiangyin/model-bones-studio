//! 编辑与观察命令。命令是唯一改变模型的入口，权限检查在执行前完成。

use std::{path::PathBuf, sync::Arc};

use glam::Vec3;

use crate::{
    asset::AssetData,
    camera::{CameraMode, CameraPreset, OutputAspect},
    environment::LocalTimeSample,
    scene::{AssetId, EnvironmentDesc, InstanceId, LightDesc, Transform},
};

use super::{
    scene_file::SceneContents,
    transform_tool::{TransformDelta, TransformKind, TransformSpace},
};

/// 一次会话命令。编辑命令会改模型，观察命令只改选择与镜头。
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// 登记资产：数据由宿主解码后传入，编辑层不做文件读写。
    ImportAsset {
        id: AssetId,
        path: Option<PathBuf>,
        data: Arc<AssetData>,
    },
    CreateInstance {
        id: InstanceId,
        name: String,
        asset: AssetId,
        parent: Option<InstanceId>,
        transform: Transform,
    },
    CreateGroup {
        id: InstanceId,
        name: String,
        parent: Option<InstanceId>,
        transform: Transform,
    },
    /// 数值输入与脚本直接写入局部变换。
    SetTransform {
        id: InstanceId,
        transform: Transform,
    },
    /// 改父节点并保持世界变换不变。
    SetParent {
        id: InstanceId,
        parent: Option<InstanceId>,
    },
    /// 新建分组并把成员挂到分组下，成员世界变换不变。
    Group {
        id: InstanceId,
        name: String,
        members: Vec<InstanceId>,
    },
    /// 复制子树：根节点使用给定新 ID，其余节点按子树顺序派生。
    Duplicate {
        source: InstanceId,
        id: InstanceId,
    },
    SetVisible {
        id: InstanceId,
        visible: bool,
    },
    SetLocked {
        id: InstanceId,
        locked: bool,
    },
    SetName {
        id: InstanceId,
        name: String,
    },
    /// 替换实例引用的资产；失败时对象与选择保持不变。
    ReplaceAsset {
        id: InstanceId,
        asset: AssetId,
    },
    /// 新增一盏灯：ID 不得与已有已解释灯重复，写入时显式序列化全部字段。
    AddLight {
        light: LightDesc,
    },
    /// 整体改写一盏完全可解释的灯；命令 ID 必须与灯光描述 ID 一致。
    SetLight {
        id: String,
        light: LightDesc,
    },
    /// 删除一盏完全可解释的灯；未解释条目不会被删除。
    RemoveLight {
        id: String,
    },
    /// 整体替换环境；当前环境含未解释内容时拒绝改写。
    SetEnvironment {
        environment: EnvironmentDesc,
    },
    /// 新增机位预设：写回作者配置并记一条历史；运行模式由权限入口拒绝。
    AddCamera {
        preset: CameraPreset,
    },
    /// 更新同 ID 的机位预设，保留条目里未认识的额外字段。
    SetCamera {
        preset: CameraPreset,
    },
    /// 删除机位预设；默认机位引用同时清空。
    RemoveCamera {
        id: String,
    },
    /// 设置或清除默认机位引用（None 写 null）。
    SetDefaultCamera {
        id: Option<String>,
    },
    /// 打开场景文档：内容已由宿主从存储层读取校验，校验通过才整体替换会话。
    OpenScene {
        contents: Box<SceneContents>,
    },
    /// 保存场景：只做权限与内存一致性校验，真正写盘由宿主在成功后完成。
    SaveScene {
        path: Option<PathBuf>,
    },
    /// 重新关联资产：替换路径与 CPU 数据，实例 ID、位置与选择保留。
    RelinkAsset {
        id: AssetId,
        path: PathBuf,
        relative_path: PathBuf,
        data: Arc<AssetData>,
    },
    /// 删除子树。
    Delete {
        id: InstanceId,
    },
    Undo,
    Redo,
    /// 三轴拖动：开始记录初值。
    BeginTransform {
        id: InstanceId,
        kind: TransformKind,
        space: TransformSpace,
    },
    /// 预览：始终基于初值计算，不产生历史。
    PreviewTransform {
        delta: TransformDelta,
    },
    /// 确认：整次拖动只产生一条历史。
    CommitTransform,
    /// 取消：恢复初值，不产生历史。
    CancelTransform,
    /// 摆放贴合：沿世界落下方向吸附到最近有效支撑面，不改变已有父子关系。
    SnapToSupport {
        id: InstanceId,
    },

    /// 观察命令：选中、取消选中与镜头。
    Select {
        ids: Vec<InstanceId>,
    },
    ClearSelection,
    ViewSetCamera {
        position: Vec3,
        target: Vec3,
    },
    ViewOrbit {
        yaw_degrees: f32,
        pitch_degrees: f32,
    },
    ViewFrame,
    /// 切换机位：None 采用预设 transition_secs（缺省 0.5 秒），Some(0) 直接切换。
    ViewSwitchCamera {
        id: String,
        transition_secs: Option<f32>,
    },
    /// 探测到目标机位的净空与连续路径，不改变相机姿态或活动机位。
    ViewProbeCameraPath {
        id: String,
        transition_secs: Option<f32>,
    },
    /// 以累计时间推进当前机位过渡，保证不同帧率等时刻结果一致。
    ViewAdvanceTransition {
        delta_secs: f32,
    },
    /// 切换观察模式；目标模式可显式给出目标对象，缺省沿用当前目标或选择。
    ViewSetObserveMode {
        mode: CameraMode,
        target_object: Option<String>,
    },
    /// 设置运行时输出画幅；None 表示跟随窗口比例。
    ViewSetOutputAspect {
        aspect: Option<OutputAspect>,
    },
    /// 自由飞行：沿相机自身前/右/上方向平移（米），不改变朝向。
    ViewFly {
        forward: f32,
        right: f32,
        up: f32,
    },
    /// 自由转向：偏航绕世界 Y，俯仰绕相机局部 X。
    ViewLook {
        yaw_degrees: f32,
        pitch_degrees: f32,
    },
    /// 开发固定时刻：None 表示恢复宿主现实时间；仅编辑模式有效，不写入场景。
    ViewSetFixedTime {
        time: Option<LocalTimeSample>,
    },
}

/// 命令类别：编辑命令改模型，观察命令不改模型，载入命令替换整场。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    Edit,
    View,
    /// 打开已由存储层校验过的场景文档；运行模式允许只读载入。
    Load,
}

impl Command {
    pub fn kind(&self) -> CommandKind {
        match self {
            Command::Select { .. }
            | Command::ClearSelection
            | Command::ViewSetCamera { .. }
            | Command::ViewOrbit { .. }
            | Command::ViewFrame
            | Command::ViewSwitchCamera { .. }
            | Command::ViewProbeCameraPath { .. }
            | Command::ViewAdvanceTransition { .. }
            | Command::ViewSetObserveMode { .. }
            | Command::ViewSetOutputAspect { .. }
            | Command::ViewFly { .. }
            | Command::ViewLook { .. }
            | Command::ViewSetFixedTime { .. } => CommandKind::View,
            Command::OpenScene { .. } => CommandKind::Load,
            _ => CommandKind::Edit,
        }
    }

    /// 命令名，用于权限拒绝与历史条目的可读标签。
    pub fn name(&self) -> &'static str {
        match self {
            Command::ImportAsset { .. } => "导入资产",
            Command::CreateInstance { .. } => "创建实例",
            Command::CreateGroup { .. } => "创建分组",
            Command::SetTransform { .. } => "设置变换",
            Command::SetParent { .. } => "设置父节点",
            Command::Group { .. } => "分组",
            Command::Duplicate { .. } => "复制",
            Command::SetVisible { .. } => "设置可见性",
            Command::SetLocked { .. } => "设置锁定",
            Command::SetName { .. } => "重命名",
            Command::ReplaceAsset { .. } => "替换资产",
            Command::AddLight { .. } => "新增灯光",
            Command::SetLight { .. } => "设置灯光",
            Command::RemoveLight { .. } => "删除灯光",
            Command::SetEnvironment { .. } => "设置环境",
            Command::OpenScene { .. } => "打开场景",
            Command::AddCamera { .. } => "新增机位",
            Command::SetCamera { .. } => "更新机位",
            Command::RemoveCamera { .. } => "删除机位",
            Command::SetDefaultCamera { .. } => "设置默认机位",
            Command::SaveScene { .. } => "保存场景",
            Command::RelinkAsset { .. } => "重新关联资产",
            Command::Delete { .. } => "删除",
            Command::Undo => "撤销",
            Command::Redo => "重做",
            Command::BeginTransform { .. } => "开始变换",
            Command::PreviewTransform { .. } => "预览变换",
            Command::CommitTransform => "确认变换",
            Command::CancelTransform => "取消变换",
            Command::SnapToSupport { .. } => "贴合支撑",
            Command::Select { .. } => "选中",
            Command::ClearSelection => "取消选中",
            Command::ViewSetCamera { .. } => "设置镜头",
            Command::ViewOrbit { .. } => "环绕镜头",
            Command::ViewFrame => "取景",
            Command::ViewSwitchCamera { .. } => "切换机位",
            Command::ViewProbeCameraPath { .. } => "探测机位路径",
            Command::ViewAdvanceTransition { .. } => "推进机位过渡",
            Command::ViewSetObserveMode { .. } => "设置观察模式",
            Command::ViewSetOutputAspect { .. } => "设置输出画幅",
            Command::ViewFly { .. } => "自由移动镜头",
            Command::ViewLook { .. } => "自由转向镜头",
            Command::ViewSetFixedTime { .. } => "设置固定时刻",
        }
    }
}

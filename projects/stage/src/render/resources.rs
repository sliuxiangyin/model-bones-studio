//! 场景 GPU 资源登记：资产上传的复用、材质绑定组缓存与环境纹理缓存。
//!
//! 资产按已解码对象（同一个 Arc<AssetData>）复用物理上传；不同路径的独立副本
//! 即使字节相同也各自上传。光照路径的材质绑定组按物理分配惰性建立一次，
//! 环境纹理按已解码的 HDRI 对象缓存，同一张环境图只预计算并上传一次。

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Result, anyhow};

use crate::{asset::AssetData, environment::HdrImage, scene::AssetId};

use super::{
    device::GpuContext,
    gpu_asset::{GpuAsset, GpuResourceStats, upload_asset},
    lit::{GpuEnvironment, LitPipelines, create_environment},
    pipeline::ScenePipeline,
};

/// 一次实际 GPU 上传的产物：缓冲、纹理与两套材质绑定组。
struct GpuAllocation {
    gpu: GpuAsset,
    /// P1 无光照管线的基础色绑定组，下标与资产图像一致。
    texture_groups: Vec<wgpu::BindGroup>,
    /// 光照路径的材质绑定组，下标与资产材质一致；首次用到时建立。
    lit_groups: OnceLock<Vec<wgpu::BindGroup>>,
}

/// 已登记的资产：逻辑 ID 指向已解码数据与共享的 GPU 物理分配。
pub struct LoadedAsset {
    pub data: Arc<AssetData>,
    allocation: Arc<GpuAllocation>,
}

impl LoadedAsset {
    /// 该逻辑资产引用的 GPU 网格与纹理。
    pub fn gpu(&self) -> &GpuAsset {
        &self.allocation.gpu
    }

    pub(super) fn texture_group(&self, index: usize) -> &wgpu::BindGroup {
        &self.allocation.texture_groups[index]
    }

    /// 是否与其他逻辑资产共享同一次物理上传。
    pub fn shares_allocation_with(&self, other: &LoadedAsset) -> bool {
        Arc::ptr_eq(&self.allocation, &other.allocation)
    }
}

/// 一次上传后的环境：纹理组与绑定组。
pub struct GpuEnvironmentEntry {
    pub gpu: GpuEnvironment,
    pub group: wgpu::BindGroup,
}

struct EnvironmentCacheEntry {
    key: usize,
    /// 只为让解码对象活到缓存失效，保证指针键不被复用。
    _image: Arc<HdrImage>,
    allocation: Arc<GpuEnvironmentEntry>,
}

/// 一次资产同步的结果：移除的旧逻辑资产、实际新上传的资产与失败项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetSyncReport {
    pub removed: Vec<AssetId>,
    pub uploaded: Vec<AssetId>,
    pub failed: Vec<(AssetId, String)>,
}

/// 场景用到的全部 GPU 资产，按资产 ID 索引。
///
/// 不同资产 ID 引用同一份已解码资源（同一个 Arc<AssetData>，例如同一规范化路径
/// 经缓存只解码一次）时复用同一次 GPU 上传；不同路径的独立副本即使字节相同也各自上传。
#[derive(Default)]
pub struct SceneResources {
    assets: BTreeMap<AssetId, LoadedAsset>,
    environments: Mutex<Vec<EnvironmentCacheEntry>>,
}

impl SceneResources {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个资产；同一已解码资源复用物理分配，同 ID 再次登记会替换旧引用。
    pub fn insert(
        &mut self,
        context: &GpuContext,
        pipeline: &ScenePipeline,
        id: AssetId,
        data: Arc<AssetData>,
    ) -> Result<()> {
        let shared = self
            .assets
            .values()
            .find(|asset| Arc::ptr_eq(&asset.data, &data))
            .map(|asset| Arc::clone(&asset.allocation));
        let allocation = match shared {
            Some(allocation) => allocation,
            None => {
                let gpu = upload_asset(context, &data)?;
                let texture_groups = gpu
                    .textures
                    .iter()
                    .map(|texture| pipeline.texture_bind_group(context, &texture.view))
                    .collect();
                Arc::new(GpuAllocation {
                    gpu,
                    texture_groups,
                    lit_groups: OnceLock::new(),
                })
            }
        };
        self.assets.insert(id, LoadedAsset { data, allocation });
        Ok(())
    }

    pub fn get(&self, id: &AssetId) -> Option<&LoadedAsset> {
        self.assets.get(id)
    }

    pub fn len(&self) -> usize {
        self.assets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// 当前登记的资产 ID，按字典序。
    pub fn asset_ids(&self) -> Vec<AssetId> {
        self.assets.keys().cloned().collect()
    }

    /// 已登记资产引用的已解码对象；宿主据此判断同一 ID 是否换了数据。
    pub fn asset_data(&self, id: &AssetId) -> Option<&Arc<AssetData>> {
        self.assets.get(id).map(|asset| &asset.data)
    }

    /// 把 GPU 资产表同步到给定清单：移除清单外的旧 ID，上传新增或换了数据的资产。
    ///
    /// 同一已解码对象（同一个 `Arc`）只上传一次并共享物理分配；单个上传失败记入
    /// `failed` 而继续处理其余资产，由调用方决定是否视为致命错误。
    pub fn sync_assets(
        &mut self,
        context: &GpuContext,
        pipeline: &ScenePipeline,
        assets: &[(AssetId, Arc<AssetData>)],
    ) -> AssetSyncReport {
        let keep: BTreeSet<AssetId> = assets.iter().map(|(id, _)| id.clone()).collect();
        let removed = self.retain_asset_ids(&keep);
        let mut uploaded = Vec::new();
        let mut failed = Vec::new();
        for (id, data) in assets {
            let fresh = self
                .asset_data(id)
                .is_some_and(|existing| Arc::ptr_eq(existing, data));
            if fresh {
                continue;
            }
            match self.insert(context, pipeline, id.clone(), Arc::clone(data)) {
                Ok(()) => uploaded.push(id.clone()),
                Err(error) => failed.push((id.clone(), format!("{error:#}"))),
            }
        }
        AssetSyncReport {
            removed,
            uploaded,
            failed,
        }
    }

    /// 只保留集合内的资产登记，移除其余逻辑引用；返回被移除的资产 ID。
    ///
    /// 被移除资产独占的物理分配随最后一个引用释放；仍被保留资产共享的分配继续复用。
    pub fn retain_asset_ids(&mut self, keep: &BTreeSet<AssetId>) -> Vec<AssetId> {
        let removed: Vec<AssetId> = self
            .assets
            .keys()
            .filter(|id| !keep.contains(*id))
            .cloned()
            .collect();
        for id in &removed {
            self.assets.remove(id);
        }
        removed
    }

    /// 资产级 GPU 资源汇总：逻辑引用按 ID 计数，物理分配只累计唯一上传的分配。
    pub fn gpu_stats(&self) -> GpuResourceStats {
        let mut total = GpuResourceStats {
            logical_assets: self.assets.len(),
            ..GpuResourceStats::default()
        };
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for asset in self.assets.values() {
            let key = Arc::as_ptr(&asset.allocation) as usize;
            if seen.insert(key) {
                total.accumulate(&asset.allocation.gpu.stats);
            }
        }
        total.logical_assets = self.assets.len();
        total
    }

    /// 光照路径的材质绑定组；没有材质或下标越界时返回默认材质。
    pub fn lit_material_group<'a>(
        &'a self,
        context: &GpuContext,
        lit: &'a LitPipelines,
        id: &AssetId,
        material: Option<usize>,
    ) -> Result<&'a wgpu::BindGroup> {
        let loaded = self
            .assets
            .get(id)
            .ok_or_else(|| anyhow!("资产 {} 尚未上传到 GPU", id.as_str()))?;
        let Some(index) = material.filter(|index| *index < loaded.data.materials.len()) else {
            return Ok(&lit.default_material);
        };
        let allocation = &loaded.allocation;
        let data = &loaded.data;
        let groups = allocation.lit_groups.get_or_init(|| {
            (0..data.materials.len())
                .map(|material_index| {
                    let material = &data.materials[material_index];
                    let views = [
                        texture_view(allocation, lit, 0, material.base_color_texture),
                        texture_view(allocation, lit, 1, material.metallic_roughness_texture),
                        texture_view(allocation, lit, 2, material.normal_texture),
                        texture_view(allocation, lit, 3, material.occlusion_texture),
                        texture_view(allocation, lit, 4, material.emissive_texture),
                    ];
                    lit.material_bind_group(&context.device, views)
                })
                .collect()
        });
        Ok(&groups[index])
    }

    /// 环境纹理：同一已解码对象只预计算并上传一次。
    pub fn insert_environment(
        &self,
        context: &GpuContext,
        lit: &LitPipelines,
        image: &Arc<HdrImage>,
    ) -> Result<Arc<GpuEnvironmentEntry>> {
        let key = Arc::as_ptr(image) as usize;
        if let Some(entry) = self.environment(image) {
            return Ok(entry);
        }
        let gpu = create_environment(context, image)?;
        let group = lit.lighting_bind_group(&context.device, &gpu);
        let allocation = Arc::new(GpuEnvironmentEntry { gpu, group });
        let mut cache = self
            .environments
            .lock()
            .map_err(|_| anyhow!("环境纹理缓存的锁已损坏"))?;
        cache.push(EnvironmentCacheEntry {
            key,
            _image: Arc::clone(image),
            allocation: Arc::clone(&allocation),
        });
        Ok(allocation)
    }

    /// 已上传过的环境纹理。
    pub fn environment(&self, image: &Arc<HdrImage>) -> Option<Arc<GpuEnvironmentEntry>> {
        let key = Arc::as_ptr(image) as usize;
        let cache = self.environments.lock().ok()?;
        cache
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| Arc::clone(&entry.allocation))
    }

    /// 当前缓存的环境纹理条目数。
    pub fn environment_count(&self) -> usize {
        self.environments
            .lock()
            .map(|cache| cache.len())
            .unwrap_or(0)
    }

    /// 只保留与 `keep` 同一已解码对象的环境缓存；`None` 全部清空。返回移除的条目数。
    ///
    /// 用于切场景后释放旧场景的 HDRI 预计算与 GPU 纹理，避免旧环境残留。
    pub fn retain_environment(&self, keep: Option<&Arc<HdrImage>>) -> usize {
        let Ok(mut cache) = self.environments.lock() else {
            return 0;
        };
        let before = cache.len();
        match keep {
            Some(image) => cache.retain(|entry| Arc::ptr_eq(&entry._image, image)),
            None => cache.clear(),
        }
        before - cache.len()
    }
}

/// 取资产贴图视图；缺贴图或下标越界时用默认视图。
fn texture_view<'a>(
    allocation: &'a GpuAllocation,
    lit: &'a LitPipelines,
    slot: usize,
    index: Option<usize>,
) -> &'a wgpu::TextureView {
    index
        .and_then(|index| allocation.gpu.textures.get(index))
        .map_or(&lit.default_views[slot], |texture| &texture.view)
}

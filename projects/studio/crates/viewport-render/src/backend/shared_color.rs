//! Immutable base colour only. Each renderer owns its mutable illumination and bindings.
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex, Weak};

struct Slot {
    device: wgpu::Device,
    key: [u8; 32],
    texture: Mutex<Option<wgpu::Texture>>,
}

pub(super) struct SharedColor {
    _owner: Arc<Slot>,
    pub texture: wgpu::Texture,
}

fn key(size: u32, layers: &[Vec<u8>]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(size.to_le_bytes());
    for layer in layers {
        digest.update(layer.len().to_le_bytes());
        digest.update(layer);
    }
    digest.finalize().into()
}

fn slot(device: &wgpu::Device, key: [u8; 32]) -> Arc<Slot> {
    static LIVE: Mutex<Vec<Weak<Slot>>> = Mutex::new(Vec::new());
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.retain(|entry| entry.strong_count() > 0);
    if let Some(found) = live
        .iter()
        .filter_map(Weak::upgrade)
        .find(|s| s.key == key && &s.device == device)
    {
        return found;
    }
    let entry = Arc::new(Slot {
        device: device.clone(),
        key,
        texture: Mutex::new(None),
    });
    live.push(Arc::downgrade(&entry));
    entry
}

pub(super) fn acquire(
    device: &wgpu::Device,
    size: u32,
    layers: &[Vec<u8>],
    upload: impl FnOnce() -> Result<Option<wgpu::Texture>>,
) -> Result<Option<SharedColor>> {
    let owner = slot(device, key(size, layers));
    // Only identical uploads wait for each other. Publish after mip submission on the shared queue.
    let mut ready = owner.texture.lock().unwrap_or_else(|e| e.into_inner());
    let texture = if let Some(texture) = ready.as_ref() {
        if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
            println!(
                "[load] GPU base colour reused: {} layers at {size}px",
                layers.len()
            );
        }
        texture.clone()
    } else {
        let Some(texture) = upload()? else {
            return Ok(None);
        };
        *ready = Some(texture.clone());
        texture
    };
    drop(ready);
    Ok(Some(SharedColor {
        _owner: owner,
        texture,
    }))
}

#[test]
#[ignore = "requires GPU and a real GLB"]
fn simultaneous_renderers_share_and_release_color() -> Result<()> {
    use super::GpuRenderer;
    let path = crate::runtime::test_model_path()?;
    let first = pollster::block_on(GpuRenderer::new_with_size(&path, 256, 256))?;
    let weak = Arc::downgrade(&first._texture_array._owner);
    let second = pollster::block_on(GpuRenderer::new_with_size(&path, 256, 256))?;
    assert_eq!(first._texture_array.texture, second._texture_array.texture);
    assert_ne!(first.index_buffer, second.index_buffer);
    assert_ne!(first.vertex_buffer, second.vertex_buffer);
    assert_ne!(first.texture_group, second.texture_group);
    drop(first);
    assert!(weak.upgrade().is_some());
    drop(second);
    assert!(weak.upgrade().is_none());
    Ok(())
}

#[test]
fn ordered_pixels_and_dimensions_define_identity() {
    let layers = [vec![1, 2], vec![3, 4]];
    assert_ne!(key(1, &layers), key(2, &layers));
    assert_ne!(key(1, &layers), key(1, &[vec![3, 4], vec![1, 2]]));
    assert_ne!(key(1, &layers), key(1, &[vec![1, 2], vec![3, 5]]));
}

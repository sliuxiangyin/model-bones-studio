//! Per-model queues: dropping the stream revokes publication and cancels queued work.
use super::*;
use illumination::DeferredLight;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;

pub(super) type Textures = (
    super::shared_color::SharedColor,
    wgpu::BindGroup,
    DeferredLight,
);
type Shapes = (
    Option<Arc<Mutex<sculpt::StudioSculpt>>>,
    Option<MorphRuntime>,
);
pub(crate) type Model = (LoadedCharacter, gltf::Gltf, Vec<u32>);
struct Inputs {
    model: LoadedCharacter,
    file: gltf::Gltf,
    images: Vec<u32>,
    path: PathBuf,
}

enum Update {
    Textures(Result<Textures>),
    Shapes(Result<Shapes>),
}
#[derive(Default)]
pub(super) struct Stream {
    inputs: Option<Inputs>,
    rx: Option<mpsc::Receiver<Update>>,
    stop: Arc<AtomicBool>,
    textures: bool,
    shapes: bool,
    errors: Vec<String>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn shapes(model: &LoadedCharacter, path: &Path) -> Result<Shapes> {
    use model_core::project::{Group, data_path, files};
    let sidecar = data_path(path, Group::Morphs, files::FACEIT_MORPHS)?;
    let sculpt = sculpt::StudioSculpt::load(model, &sidecar)?;
    let runtime = sculpt
        .as_ref()
        .filter(|_| sidecar.exists())
        .map(|s| s.runtime())
        .transpose()?;
    Ok((sculpt.map(|s| Arc::new(Mutex::new(s))), runtime))
}

pub(super) fn prepare(model: &LoadedCharacter, path: &Path, defer: bool) -> Result<Shapes> {
    if defer {
        Ok((None, None))
    } else {
        shapes(model, path)
    }
}

pub(super) struct TextureJob {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    mips: resources::MipChain,
}
fn texture_cache(path: &Path) -> Option<PathBuf> {
    use model_core::project::{Group, data_dir};
    data_dir(path, Group::Cache)
        .ok()
        .map(|dir| dir.join("textures"))
}

impl TextureJob {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        mips: &resources::MipChain,
    ) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout: layout.clone(),
            mips: mips.clone(),
        }
    }
    pub(super) fn initial(
        &self,
        source: (gltf::Gltf, Vec<u32>),
        vertices: &[Vertex],
        parts: &[model_core::loader::MeshPart],
        snapshot: Option<LoadedCharacter>,
        path: &Path,
    ) -> Result<(Textures, Stream)> {
        let mut stream = Stream::default();
        let Some(model) = snapshot else {
            return Ok((
                resources::create_texture_resources(
                    &self.device,
                    &self.queue,
                    &self.layout,
                    source,
                    texture_cache(path).as_deref(),
                    parts,
                    vertices,
                    &self.mips,
                )?,
                stream,
            ));
        };
        // One white pixel for every valid layer: keep material factors, UV and picking unchanged.
        let (file, images) = source;
        let white = vec![vec![255; 4]; images.len().max(1)];
        let placeholder = resources::upload_layers(
            &self.device,
            &self.queue,
            &self.layout,
            vertices,
            &self.mips,
            1,
            white,
            super::material::views(&self.device, &self.queue, None, &|| false)?,
        )?;
        stream.shapes = true;
        stream.textures = !images.is_empty() || file.materials().len() != 0;
        stream.inputs = Some(Inputs {
            model,
            file,
            images,
            path: path.to_owned(),
        });
        Ok((placeholder, stream))
    }
    fn finish(
        self,
        file: gltf::Gltf,
        ids: Vec<u32>,
        cache: Option<&Path>,
        parts: &[model_core::loader::MeshPart],
        stop: &AtomicBool,
    ) -> Result<Textures> {
        let limit = resources::texture_cap(
            self.device.limits().max_texture_dimension_2d,
            ids.len(),
            true,
        );
        let (size, pixels) = model_core::loader::cached_layers(&file, &ids, limit, cache, || {
            stop.load(Ordering::Acquire)
        })?;
        let material = super::material::views(
            &self.device,
            &self.queue,
            Some((&file, parts, cache)),
            &|| stop.load(Ordering::Acquire),
        )?;
        drop(file);
        anyhow::ensure!(!stop.load(Ordering::Acquire), "cancelled");
        // The compact indices have already been validated against the placeholder array.
        resources::upload_layers(
            &self.device,
            &self.queue,
            &self.layout,
            &[],
            &self.mips,
            size,
            pixels,
            material,
        )
    }
}

// A rapid sequence of opens must not decode several sets of 8K images at once.
static TEXTURES: Mutex<()> = Mutex::new(());
static SHAPES: Mutex<()> = Mutex::new(());
// Cancelled waiters release their GLB/snapshot without waiting behind a large decode.
fn permit(
    lock: &'static Mutex<()>,
    stop: &AtomicBool,
) -> Option<std::sync::MutexGuard<'static, ()>> {
    while !stop.load(Ordering::Acquire) {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                thread::sleep(std::time::Duration::from_millis(10))
            }
        }
    }
    None
}

impl GpuRenderer {
    /// Called after the first successful geometry draw, never by synchronous offline renders.
    pub fn start_background(&mut self) {
        let Some(Inputs {
            model,
            file,
            images,
            path,
        }) = self.streaming.inputs.take()
        else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.streaming.rx = Some(rx);
        if self.streaming.textures {
            let texture_path = path.clone();
            let started = std::time::Instant::now();
            let parts = model.parts.clone();
            let job = TextureJob::new(
                &self.device,
                &self.queue,
                &self.texture_layout,
                &self.mip_chain,
            );
            let send = tx.clone();
            let stop = self.streaming.stop.clone();
            thread::spawn(move || {
                let Some(_permit) = permit(&TEXTURES, &stop) else {
                    return;
                };
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let cache = texture_cache(&texture_path);
                let result = job.finish(file, images, cache.as_deref(), &parts, &stop);
                if !stop.load(Ordering::Acquire) {
                    model_core::arp::binding_store::timing(
                        &texture_path,
                        "后台贴图排队与加载",
                        started.elapsed(),
                    );
                }
                let _ = send.send(Update::Textures(result));
            });
        }
        let stop = self.streaming.stop.clone();
        thread::spawn(move || {
            let Some(_permit) = permit(&SHAPES, &stop) else {
                return;
            };
            if !stop.load(Ordering::Acquire) {
                let _ = tx.send(Update::Shapes(shapes(&model, &path)));
            }
        });
    }
    pub fn loading_textures(&self) -> bool {
        self.streaming.textures
    }
    pub fn loading_shapes(&self) -> bool {
        self.streaming.shapes
    }
    pub fn stream_errors(&self) -> &[String] {
        &self.streaming.errors
    }
    fn install_shapes(&mut self, (sculpt, runtime): Shapes) -> Result<()> {
        let count = self.vertex_buffer.size() as usize / std::mem::size_of::<Vertex>();
        let (offsets, entries, group) = resources::create_morph_resources(
            &self.device,
            &self.queue,
            &self.morph_layout,
            runtime.as_ref(),
            count,
            &self.morph_weights_buffer,
            &self.weight_heat_buffer,
        )?;
        self._morph_offsets_buffer = offsets;
        self._morph_entries_buffer = entries;
        self.morph_group = group;
        self.morph_state =
            MorphState::with_shape_count(runtime.as_ref().map_or(0, |m| m.names.len()));
        self.morph_runtime = runtime;
        self.sculpt = sculpt;
        self.cached_morph = None;
        Ok(())
    }
    /// Nonblocking. Only the receiver owned by the displayed model can publish.
    pub fn poll_background(&mut self) -> bool {
        let Some(rx) = &self.streaming.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(Update::Textures(result)) => {
                self.streaming.textures = false;
                match result {
                    Ok((array, group, light)) => {
                        self._texture_array = array;
                        self.texture_group = group;
                        self.light = light;
                        self.cached_shading = None;
                    }
                    Err(e) => self.streaming.errors.push(format!("贴图：{e:#}")),
                }
            }
            Ok(Update::Shapes(result)) => {
                self.streaming.shapes = false;
                if let Err(e) = result.and_then(|s| self.install_shapes(s)) {
                    self.streaming.errors.push(format!("形态键：{e:#}"));
                }
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.streaming.rx = None;
                if !self.loading_shapes() && !self.loading_textures() {
                    return false;
                }
                self.streaming.errors.push("后台资源任务中断".into());
                self.streaming.shapes = false;
                self.streaming.textures = false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacing_stream_cancels_queued_work_and_rejects_late_results() {
        let (tx, rx) = mpsc::channel();
        let mut old = Stream::default();
        old.rx = Some(rx);
        let token = old.stop.clone();
        drop(old);
        assert!(token.load(Ordering::Acquire));
        assert!(permit(&TEXTURES, &token).is_none());
        assert!(tx.send(Update::Shapes(Ok((None, None)))).is_err());
        assert!(!Stream::default().stop.load(Ordering::Acquire));
    }
}

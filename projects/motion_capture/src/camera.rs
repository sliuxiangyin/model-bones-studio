//! Webcam capture (nokhwa native backend) and RGBA normalization.
//! Disable the `camera` feature to build a data-only library with no capture deps.

use anyhow::{Context as _, Result};
use nokhwa::pixel_format::RgbAFormat;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use nokhwa::Camera;

/// One captured frame in tightly packed RGBA8.
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// List available cameras as human-readable descriptions.
pub fn list_cameras() -> Result<Vec<String>> {
    let cameras = nokhwa::query(ApiBackend::Auto).context("failed to query cameras")?;
    Ok(cameras
        .into_iter()
        .map(|c| format!("{}: {} ({})", c.index(), c.human_name(), c.description()))
        .collect())
}

/// An opened camera stream.
pub struct CameraCapture {
    camera: Camera,
}

impl CameraCapture {
    /// Open camera `index`, requesting RGBA frames closest to `width` x `height`.
    pub fn open(index: u32, width: u32, height: u32) -> Result<Self> {
        let target = nokhwa::utils::Resolution::new(width, height);
        let format = RequestedFormat::new::<RgbAFormat>(RequestedFormatType::HighestResolution(target));
        let mut camera = Camera::new(CameraIndex::Index(index), format)
            .with_context(|| format!("failed to open camera {index}"))?;
        camera.open_stream().with_context(|| format!("failed to start camera {index} stream"))?;
        Ok(Self { camera })
    }

    /// Block until the next frame arrives and return it as RGBA8.
    ///
    /// nokhwa hands back the camera's raw frame (YUYV, NV12 or MJPEG), not the
    /// requested pixel format, so the buffer is decoded to RGBA here.
    pub fn next_frame(&mut self) -> Result<CapturedFrame> {
        let buffer = self.camera.frame().context("failed to read camera frame")?;
        let (width, height) = (buffer.resolution().width(), buffer.resolution().height());
        let decoded = buffer
            .decode_image::<RgbAFormat>()
            .context("failed to decode camera frame to RGBA")?;
        let rgba = decoded.into_raw();
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            anyhow::bail!(
                "decoded camera frame is {} bytes but {width}x{height} RGBA needs {expected}",
                rgba.len()
            );
        }
        Ok(CapturedFrame { width, height, rgba })
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        let _ = self.camera.stop_stream();
    }
}

/// Accept RGBA or RGB24 camera buffers and return tightly packed RGBA8.
pub fn normalize_rgba(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let pixels = width as usize * height as usize;
    if bytes.len() == pixels * 4 {
        Ok(bytes.to_vec())
    } else if bytes.len() == pixels * 3 {
        let mut rgba = Vec::with_capacity(pixels * 4);
        for chunk in bytes.chunks_exact(3) {
            rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
        }
        Ok(rgba)
    } else {
        anyhow::bail!(
            "camera frame is {} bytes but {width}x{height} RGBA/RGB needs {} or {}",
            bytes.len(),
            pixels * 4,
            pixels * 3
        )
    }
}

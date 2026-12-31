//! 视口布局换算：窗口逻辑像素坐标扣除面板偏移并乘以缩放，得到视口像素坐标。

/// 视口在窗口里的矩形，单位是逻辑像素（原点在窗口左上）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportLayout {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ViewportLayout {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 视口的物理像素尺寸。
    pub fn pixel_size(&self, scale: f32) -> (f32, f32) {
        (self.width * scale, self.height * scale)
    }

    /// 窗口坐标换算成视口像素坐标；落在视口外或缩放非法时返回 `None`。
    ///
    /// 缩放取窗口的 `scale_factor`，面板偏移由宿主按实际布局给出，
    /// 两者都在这里统一处理，拾取与拖动共用同一条换算路径。
    pub fn to_viewport(&self, window_x: f32, window_y: f32, scale: f32) -> Option<(f32, f32)> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let (width, height) = self.pixel_size(scale);
        let x = (window_x - self.x) * scale;
        let y = (window_y - self.y) * scale;
        if x < 0.0 || y < 0.0 || x >= width || y >= height {
            return None;
        }
        Some((x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> ViewportLayout {
        // 左侧 240 逻辑像素的层级树、上方 40 逻辑像素的工具条。
        ViewportLayout::new(240.0, 40.0, 800.0, 600.0)
    }

    #[test]
    fn subtracts_panel_offset_before_scaling() {
        let (x, y) = layout().to_viewport(240.0, 40.0, 1.0).unwrap();
        assert_eq!((x, y), (0.0, 0.0));
        let (x, y) = layout().to_viewport(440.0, 140.0, 1.0).unwrap();
        assert_eq!((x, y), (200.0, 100.0));
    }

    #[test]
    fn applies_device_scale_factor() {
        let (x, y) = layout().to_viewport(440.0, 140.0, 1.25).unwrap();
        assert!((x - 250.0).abs() < 1e-4 && (y - 125.0).abs() < 1e-4);
        let (width, height) = layout().pixel_size(1.25);
        assert!((width - 1000.0).abs() < 1e-4 && (height - 750.0).abs() < 1e-4);
    }

    #[test]
    fn rejects_points_outside_the_viewport_and_bad_scale() {
        assert!(layout().to_viewport(239.0, 100.0, 1.0).is_none());
        assert!(layout().to_viewport(300.0, 39.0, 1.0).is_none());
        assert!(layout().to_viewport(1040.0, 100.0, 1.0).is_none());
        assert!(layout().to_viewport(1040.0, 640.0, 1.0).is_none());
        assert!(layout().to_viewport(300.0, 100.0, 0.0).is_none());
        assert!(layout().to_viewport(300.0, 100.0, f32::NAN).is_none());
    }
}

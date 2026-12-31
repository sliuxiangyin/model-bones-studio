//! 输出画幅内框：把固定 16:9 / 9:16 画面放进任意窗口视口，四周留黑边。

use super::preset::OutputAspect;

/// 视口内的像素矩形，原点左上、物理像素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub const fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// 在 viewport 内取最大的精确比例矩形并居中；整数倍 16x9 / 9x16 保证圆不变形。
    pub fn fit_aspect(viewport_width: u32, viewport_height: u32, aspect: OutputAspect) -> Self {
        if viewport_width == 0 || viewport_height == 0 {
            return Self::full(viewport_width, viewport_height);
        }
        let (unit_w, unit_h) = aspect.ratio_parts();
        let scale = (viewport_width / unit_w).min(viewport_height / unit_h);
        if scale == 0 {
            return Self::full(viewport_width, viewport_height);
        }
        let width = unit_w * scale;
        let height = unit_h * scale;
        Self {
            x: (viewport_width - width) / 2,
            y: (viewport_height - height) / 2,
            width,
            height,
        }
    }

    pub fn is_full(&self, viewport_width: u32, viewport_height: u32) -> bool {
        self.x == 0 && self.y == 0 && self.width == viewport_width && self.height == viewport_height
    }

    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_16_9_and_9_16_are_exact_and_centered() {
        let wide = PixelRect::fit_aspect(1000, 700, OutputAspect::Landscape16x9);
        assert_eq!((wide.width, wide.height), (992, 558));
        assert_eq!(wide.width % 16, 0);
        assert_eq!(wide.height % 9, 0);
        assert!((wide.width as f32 / wide.height as f32 - 16.0 / 9.0).abs() < 1e-6);
        assert_eq!((wide.x, wide.y), (4, 71));

        let tall = PixelRect::fit_aspect(1000, 700, OutputAspect::Portrait9x16);
        assert_eq!((tall.width, tall.height), (387, 688));
        assert_eq!(tall.width % 9, 0);
        assert_eq!(tall.height % 16, 0);
        assert!((tall.width as f32 / tall.height as f32 - 9.0 / 16.0).abs() < 1e-6);
        assert_eq!((tall.x, tall.y), (306, 6));
        assert!(wide.contains(8, 75));
        assert!(wide.contains(995, 628));
        assert!(!wide.contains(3, 75));
        assert!(!wide.contains(996, 628));
        assert!(tall.contains(310, 10));
        assert!(!tall.contains(305, 10));
    }
}

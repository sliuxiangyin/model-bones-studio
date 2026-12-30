//! PNG 编码、原子落盘与独立解码校验。

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};

/// 独立解码后的图像：RGBA8 紧密排列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 像素抽样校验结果。
#[derive(Debug, Clone, PartialEq)]
pub struct PixelReport {
    /// 期望的 unorm 字节。
    pub expected: [u8; 4],
    /// 抽样点：名称、坐标、实际字节。
    pub samples: Vec<(String, u32, u32, [u8; 4])>,
    /// 与期望不一致的抽样点说明，空表示全部通过。
    pub mismatches: Vec<String>,
    /// 解码字节与清屏浮点色的最大通道偏差，即 unorm 量化误差。
    pub max_quantization_error: f64,
}

/// unorm 量化：字节 = round(c × 255)，与 Rgba8Unorm 目标的写入一致。
pub fn unorm8(color: [f64; 4]) -> [u8; 4] {
    let quantize = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        quantize(color[0]),
        quantize(color[1]),
        quantize(color[2]),
        quantize(color[3]),
    ]
}

/// 把紧密 RGBA8 编码成 PNG 字节。
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = usize::try_from(width).context("宽度超出 usize")?
        * usize::try_from(height).context("高度超出 usize")?
        * 4;
    ensure!(
        rgba.len() == expected,
        "像素长度 {} 与 {width}x{height} 期望的 {expected} 不一致",
        rgba.len()
    );
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .context("无法从像素构造图像缓冲")?;
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .context("编码 PNG 失败")?;
    Ok(bytes.into_inner())
}

/// 落盘前校验输出路径，失败时不创建任何文件。
pub fn validate_output_path(path: &Path) -> Result<()> {
    let Some(name) = path.file_name() else {
        bail!("输出路径缺少文件名：{}", path.display());
    };
    ensure!(!name.is_empty(), "输出路径缺少文件名：{}", path.display());
    if path.is_dir() {
        bail!("输出路径已存在且是目录：{}", path.display());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && parent.exists()
        && !parent.is_dir()
    {
        bail!("输出目录不是目录：{}", parent.display());
    }
    Ok(())
}

/// 本次运行的临时文件标记：进程号、进程内序号与纳秒时间戳，并发写不会撞名。
fn next_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{sequence}-{nanos}", std::process::id())
}

/// 本次运行的临时文件路径：与目标同目录，名字带唯一标记。
fn temporary_path(directory: &Path, name: &str, token: &str) -> PathBuf {
    directory.join(format!(".{name}.{token}.tmp"))
}

/// 先在同目录独占创建本次临时文件，写完再改名；失败只清理本次创建的文件。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    write_atomic_with_token(path, bytes, &next_token())
}

/// 指定临时文件标记的原子写入，供确定性复现与测试使用。
pub fn write_atomic_with_token(path: &Path, bytes: &[u8], token: &str) -> Result<()> {
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&directory)
        .with_context(|| format!("无法创建输出目录 {}", directory.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("输出路径缺少文件名")?;
    let temporary = temporary_path(&directory, name, token);
    replace_with_temporary(&temporary, path, |file| file.write_all(bytes))
}

/// 独占创建临时文件、写入、替换目标。
///
/// 任何失败都只删除本次独占创建的临时文件：已存在的同名文件、目标文件与目录
/// 都保持原样。创建失败时本函数没有创建任何文件，因此不删除任何东西。
fn replace_with_temporary(
    temporary: &Path,
    target: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .with_context(|| {
            format!(
                "独占创建临时文件 {} 失败，已存在的同名文件不会被覆盖",
                temporary.display()
            )
        })?;
    let written = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    match written.and_then(|()| fs::rename(temporary, target)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(temporary);
            Err(error).with_context(|| format!("写入并替换 {} 失败", target.display()))
        }
    }
}

/// 从磁盘重新读入 PNG 并解码，用于独立校验。
pub fn decode_png(path: &Path) -> Result<DecodedImage> {
    let bytes = fs::read(path).with_context(|| format!("读取 {} 失败", path.display()))?;
    let decoded = image::load_from_memory(&bytes)
        .with_context(|| format!("独立解码 {} 失败", path.display()))?
        .into_rgba8();
    Ok(DecodedImage {
        width: decoded.width(),
        height: decoded.height(),
        rgba: decoded.into_raw(),
    })
}

/// 校验尺寸，并比对四角与中心像素。
pub fn check_pixels(image: &DecodedImage, clear_color: [f64; 4]) -> Result<PixelReport> {
    ensure!(
        image.width > 0 && image.height > 0,
        "解码尺寸必须大于 0，收到 {}x{}",
        image.width,
        image.height
    );
    ensure!(
        image.rgba.len()
            == usize::try_from(image.width).context("宽度超出 usize")?
                * usize::try_from(image.height).context("高度超出 usize")?
                * 4,
        "解码像素长度与尺寸 {}x{} 不一致",
        image.width,
        image.height
    );
    let expected = unorm8(clear_color);
    let last_x = image.width - 1;
    let last_y = image.height - 1;
    let points = [
        ("左上", 0, 0),
        ("右上", last_x, 0),
        ("左下", 0, last_y),
        ("右下", last_x, last_y),
        ("中心", image.width / 2, image.height / 2),
    ];

    let mut samples = Vec::with_capacity(points.len());
    let mut mismatches = Vec::new();
    let mut max_quantization_error = 0.0f64;
    for (name, x, y) in points {
        let offset = (usize::try_from(y).context("行号超出 usize")?
            * usize::try_from(image.width).context("宽度超出 usize")?
            + usize::try_from(x).context("列号超出 usize")?)
            * 4;
        let actual = [
            image.rgba[offset],
            image.rgba[offset + 1],
            image.rgba[offset + 2],
            image.rgba[offset + 3],
        ];
        if actual != expected {
            mismatches.push(format!(
                "{name}({x},{y}) 实际 {actual:?}，期望 {expected:?}"
            ));
        }
        for channel in 0..4 {
            let error = (f64::from(actual[channel]) / 255.0 - clear_color[channel]).abs();
            max_quantization_error = max_quantization_error.max(error);
        }
        samples.push((name.to_string(), x, y, actual));
    }

    Ok(PixelReport {
        expected,
        samples,
        mismatches,
        max_quantization_error,
    })
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, ffi::OsString};

    use super::*;

    fn uniform(width: u32, height: u32, color: [f64; 4]) -> Vec<u8> {
        let byte = unorm8(color);
        byte.iter()
            .copied()
            .cycle()
            .take(width as usize * height as usize * 4)
            .collect()
    }

    /// 指定测试根：仓库 workspace/tests/stage/P0/unit，不使用系统临时目录。
    fn test_root() -> PathBuf {
        let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        root.pop();
        root.pop();
        root.join("workspace/tests/stage/P0/unit")
    }

    /// 候选运行目录名：标签、进程号与尝试序号。
    fn run_dir_candidate(root: &Path, label: &str, attempt: u32) -> PathBuf {
        root.join(format!("{label}-{}-{attempt}", std::process::id()))
    }

    /// 独占创建的测试运行目录。
    ///
    /// 只记录本轮登记的文件，退出时逐个删除再删空目录；绝不复用或递归删除
    /// 来源未确认的目录，目录内残留其他文件时整目录保留。
    struct TestRunDir {
        path: PathBuf,
        created: RefCell<Vec<PathBuf>>,
    }

    impl TestRunDir {
        fn acquire(label: &str) -> Self {
            let root = test_root();
            fs::create_dir_all(&root)
                .unwrap_or_else(|error| panic!("创建测试根 {} 失败：{error}", root.display()));
            for attempt in 0..64 {
                let candidate = run_dir_candidate(&root, label, attempt);
                match fs::create_dir(&candidate) {
                    Ok(()) => {
                        return Self {
                            path: candidate,
                            created: RefCell::new(Vec::new()),
                        };
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => {
                        panic!("独占创建运行目录 {} 失败：{error}", candidate.display())
                    }
                }
            }
            panic!("在 {} 下找不到可独占创建的运行目录", root.display());
        }

        fn path(&self) -> &Path {
            &self.path
        }

        /// 登记本轮将创建的文件，退出时只删除这些文件。
        fn file(&self, name: &str) -> PathBuf {
            let path = self.path.join(name);
            self.created.borrow_mut().push(path.clone());
            path
        }
    }

    impl Drop for TestRunDir {
        fn drop(&mut self) {
            for file in self.created.borrow().iter() {
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(&self.path);
        }
    }

    fn entries(directory: &Path) -> Vec<OsString> {
        let mut names: Vec<OsString> = fs::read_dir(directory)
            .expect("读取运行目录失败")
            .map(|entry| entry.expect("读取目录项失败").file_name())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn quantizes_clear_color_to_bytes() {
        assert_eq!(unorm8([0.2, 0.4, 0.8, 1.0]), [51, 102, 204, 255]);
        assert_eq!(unorm8([0.0, 1.0, 0.5, 0.0]), [0, 255, 128, 0]);
    }

    #[test]
    fn encode_rejects_length_mismatch() {
        assert!(encode_png(2, 2, &[0u8; 15]).is_err());
        assert!(encode_png(2, 2, &[0u8; 16]).is_ok());
    }

    #[test]
    fn round_trips_through_a_temporary_file() {
        let run = TestRunDir::acquire("round-trip");
        let rgba = uniform(3, 2, [0.2, 0.4, 0.8, 1.0]);
        let png = encode_png(3, 2, &rgba).unwrap();
        let path = run.file("round-trip.png");
        write_atomic(&path, &png).unwrap();
        let decoded = decode_png(&path).unwrap();
        assert_eq!(decoded.width, 3);
        assert_eq!(decoded.height, 2);
        assert_eq!(decoded.rgba, rgba);
    }

    #[test]
    fn detects_a_wrong_pixel() {
        let mut rgba = uniform(5, 5, [0.2, 0.4, 0.8, 1.0]);
        let center = (2 * 5 + 2) * 4;
        rgba[center] = 0;
        let image = DecodedImage {
            width: 5,
            height: 5,
            rgba,
        };
        let report = check_pixels(&image, [0.2, 0.4, 0.8, 1.0]).unwrap();
        assert_eq!(report.mismatches.len(), 1);
        assert!(report.mismatches[0].contains("中心"));
    }

    #[test]
    fn accepts_a_uniform_frame() {
        let image = DecodedImage {
            width: 4,
            height: 3,
            rgba: uniform(4, 3, [0.2, 0.4, 0.8, 1.0]),
        };
        let report = check_pixels(&image, [0.2, 0.4, 0.8, 1.0]).unwrap();
        assert!(report.mismatches.is_empty());
        assert_eq!(report.samples.len(), 5);
        assert!(report.max_quantization_error < 1.0 / 255.0);
    }

    #[test]
    fn rejects_output_path_that_is_a_directory() {
        let run = TestRunDir::acquire("validate-path");
        assert!(validate_output_path(run.path()).is_err());
        assert!(validate_output_path(&run.path().join("clear.png")).is_ok());
    }

    #[test]
    fn keeps_a_preexisting_temporary_name() {
        let run = TestRunDir::acquire("conflict");
        let target = run.file("conflict.png");
        let occupied = run.file(".conflict.png.fixed.tmp");
        fs::write(&occupied, b"review-only").unwrap();

        let error = write_atomic_with_token(&target, b"new-bytes", "fixed").unwrap_err();
        assert!(format!("{error:#}").contains("独占创建临时文件"));
        assert_eq!(
            fs::read(&occupied).unwrap(),
            b"review-only",
            "已存在的同名临时文件必须保持原样"
        );
        assert!(!target.exists(), "失败时不得创建目标文件");
    }

    #[test]
    fn keeps_the_legacy_temporary_name() {
        let run = TestRunDir::acquire("legacy");
        let target = run.file("collision.png");
        let marker = run.file(".collision.png.tmp");
        fs::write(&marker, b"review-only").unwrap();

        write_atomic(&target, b"png-bytes").unwrap();

        assert_eq!(
            fs::read(&marker).unwrap(),
            b"review-only",
            "旧版固定临时名不得被覆盖"
        );
        assert_eq!(fs::read(&target).unwrap(), b"png-bytes");
        assert_eq!(
            entries(run.path()),
            vec![
                OsString::from(".collision.png.tmp"),
                OsString::from("collision.png")
            ],
            "目录内只应有标记与目标，没有本次临时文件"
        );
    }

    #[test]
    fn concurrent_writes_never_leave_partial_or_leftover_files() {
        let run = TestRunDir::acquire("concurrent");
        let target = run.file("concurrent.png");
        let payloads: Vec<Vec<u8>> = (0..4u8).map(|index| vec![b'A' + index; 4096]).collect();

        let results: Vec<Result<()>> = std::thread::scope(|scope| {
            let handles: Vec<_> = payloads
                .iter()
                .map(|payload| scope.spawn(|| write_atomic(&target, payload)))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("写入线程 panic"))
                .collect()
        });

        assert!(results.iter().any(Result::is_ok), "至少一次写入应成功");
        let final_bytes = fs::read(&target).expect("目标文件应存在");
        assert!(
            payloads.iter().any(|payload| payload == &final_bytes),
            "最终内容必须是某一次完整写入"
        );
        assert_eq!(
            entries(run.path()),
            vec![OsString::from("concurrent.png")],
            "不应残留本次临时文件"
        );
    }

    #[test]
    fn partial_write_removes_only_its_own_temporary() {
        let run = TestRunDir::acquire("partial");
        let target = run.file("partial.png");
        fs::write(&target, b"old-target").unwrap();
        let temporary = run.path().join(".partial.png.partial-token.tmp");

        let error = replace_with_temporary(&temporary, &target, |file| {
            file.write_all(b"half")?;
            Err(io::Error::other("模拟写入中途失败"))
        })
        .unwrap_err();

        assert!(format!("{error:#}").contains("模拟写入中途失败"));
        assert!(!temporary.exists(), "本次创建的临时文件必须清理");
        assert_eq!(
            fs::read(&target).unwrap(),
            b"old-target",
            "写入失败时旧目标必须保持不变"
        );
    }

    #[test]
    fn replace_failure_keeps_the_old_target() {
        let run = TestRunDir::acquire("replace");
        let target = run.path().join("occupied-dir");
        fs::create_dir(&target).unwrap();
        let inside = target.join("keep.txt");
        fs::write(&inside, b"keep").unwrap();
        let temporary = run.path().join(".occupied-dir.replace-token.tmp");

        let error = replace_with_temporary(&temporary, &target, |file| file.write_all(b"payload"))
            .unwrap_err();

        assert!(format!("{error:#}").contains("写入并替换"));
        assert!(!temporary.exists(), "本次创建的临时文件必须清理");
        assert!(target.is_dir(), "旧目标目录必须保留");
        assert_eq!(fs::read(&inside).unwrap(), b"keep", "旧目标内容必须不变");

        // 本用例自己创建的预置目录与文件，按已知名字非递归清理。
        fs::remove_file(&inside).unwrap();
        fs::remove_dir(&target).unwrap();
    }

    #[test]
    fn run_dir_skips_an_occupied_candidate_and_leaves_it_untouched() {
        let root = test_root();
        fs::create_dir_all(&root).unwrap();
        let label = format!("occupied-{}", next_token());
        let occupied = run_dir_candidate(&root, &label, 0);
        fs::create_dir(&occupied).unwrap();
        let unrelated = occupied.join("unrelated.txt");
        fs::write(&unrelated, b"keep").unwrap();

        let run = TestRunDir::acquire(&label);
        assert_ne!(run.path(), occupied, "不得复用已存在的目录");
        assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
        drop(run);

        assert!(occupied.is_dir(), "预置目录必须保留");
        assert_eq!(
            fs::read(&unrelated).unwrap(),
            b"keep",
            "预置目录内的无关文件必须不变"
        );

        // 本用例自己创建的预置目录与文件，按已知名字非递归清理。
        fs::remove_file(&unrelated).unwrap();
        fs::remove_dir(&occupied).unwrap();
    }
}

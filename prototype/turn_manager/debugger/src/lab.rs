use crate::engine::Cmd;
use anyhow::{Result, ensure};
use std::{collections::VecDeque, path::Path};
use turn_manager::{Input, PRESETS, Policy};
pub const LABELS: [&str; 9] = [
    "默认",
    "温柔",
    "理性",
    "活泼",
    "反驳",
    "强势",
    "自定义 A",
    "自定义 B",
    "自定义 C",
];
pub const SPEED: [u64; 3] = [300, 30, 10];
pub fn defaults() -> Result<Vec<Policy>> {
    (0..LABELS.len())
        .map(|i| Policy::load(PRESETS.get(i).unwrap_or(&"default")))
        .collect()
}
pub type Settings = (Vec<Policy>, usize, [u64; 3]);
pub fn path() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../configs/studio.local.json"
    ))
}
pub fn load(path: &Path) -> Result<Settings> {
    let data: Settings = serde_json::from_slice(&std::fs::read(path)?)?;
    let (ps, i, [delay, g, p]) = &data;
    ensure!(
        ps.len() == LABELS.len()
            && *i < ps.len()
            && *delay <= 3000
            && (1..=100).contains(g)
            && (1..=50).contains(p)
            && ps.iter().all(|v| v.cooldown <= 10000
                && v.matrix.iter().flatten().all(|x| *x <= 100)
                && !v.prompt.is_empty()),
        "配置参数越界"
    );
    Ok(data)
}
pub fn save(path: &Path, ps: &[Policy], i: usize, speed: [u64; 3]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&(ps, i, speed))?)?;
    load(&tmp)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}
#[derive(Default)]
pub struct Clock {
    pub start: u64,
    generate_at: u64,
    play: u64,
}
impl Clock {
    pub fn begin(now: u64, s: [u64; 3]) -> Self {
        Self {
            start: now,
            generate_at: now + s[0],
            play: now + s[0] + 1000 / s[2],
        }
    }
    pub fn due(&mut self, now: u64, s: [u64; 3]) -> (usize, bool) {
        let mut n = 0;
        while self.generate_at <= now && n < 12 {
            self.generate_at += 1000 / s[1];
            n += 1;
        }
        if self.generate_at <= now {
            self.generate_at = now + 1000 / s[1];
        }
        let play = self.play <= now;
        if play {
            self.play = (self.play + 1000 / s[2]).max(now + 1)
        }
        (n, play)
    }
    pub fn pause(&mut self, c: char) {
        self.play += turn_manager::pause_ms(c);
    }
    pub fn freeze(&mut self, delta: u64) {
        self.generate_at += delta;
        self.play += delta;
    }
}
pub fn scenario(i: usize) -> VecDeque<(u64, Cmd)> {
    let t = Input::Text;
    let q = "请问明天的天气怎么样";
    let items = match i {
        0 => vec![
            (0, q, t),
            (950, "嗯", t),
            (1350, "对对对", t),
            (1800, "等一下", t),
        ],
        1 => vec![
            (0, "你胡说", t),
            (850, "你理解错了", t),
            (1250, "别说了", t),
        ],
        4 => vec![(0, "我想问一下那个", Input::Final(0.99))],
        3 => vec![
            (0, q, Input::Final(0.99)),
            (120, "请问北京会下雨吗？", Input::Final(0.99)),
        ],
        _ => vec![
            (0, "我想问一下那个", Input::Partial(0.3)),
            (200, q, Input::Final(0.98)),
            (1100, "嗯", Input::Partial(0.35)),
            (1300, "嗯", Input::Final(0.99)),
        ],
    };
    items
        .into_iter()
        .map(|(ms, text, kind)| (ms, Cmd::Say(text.into(), kind)))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage() -> Result<()> {
        let root = std::env::temp_dir().join(format!("turnstudio-{}.json", std::process::id()));
        let ps = defaults()?;
        save(&root, &ps, 6, SPEED)?;
        assert_eq!(load(&root)?.1, 6);
        save(&root, &ps, 7, SPEED)?;
        assert_eq!(load(&root)?.1, 7);
        std::fs::remove_file(root)?;
        Ok(())
    }
    #[test]
    fn independent_clocks() {
        let mut c = Clock::begin(0, SPEED);
        assert_eq!(c.due(299, SPEED), (0, false));
        assert_eq!(c.due(300, SPEED), (1, false));
        c.freeze(50);
        assert!(!c.due(449, SPEED).1);
        assert!(c.due(450, SPEED).1);
    }
}

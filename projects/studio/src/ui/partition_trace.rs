//! Temporary, local diagnostics for the partition S + left drag only.
use super::Workspace;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub(super) struct Trace {
    file: Option<File>,
    start: Instant,
    sample: [Option<Instant>; 2],
    drag: u64,
    frames: u8,
}

impl Trace {
    pub(super) fn open() -> Self {
        let file = (|| -> anyhow::Result<File> {
            let dir = model_core::project::workdir()?.join("logs");
            std::fs::create_dir_all(&dir)?;
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("partition-s.log"))?;
            writeln!(
                f,
                "\nSESSION pid={} unix_ms={} partition-s-v2",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
            )?;
            Ok(f)
        })()
        .map_err(|e| eprintln!("partition trace: {e:#}"))
        .ok();
        Self {
            file,
            start: Instant::now(),
            sample: [None; 2],
            drag: 0,
            frames: 1,
        }
    }
}

impl Workspace {
    pub(crate) fn trace_input(&mut self, event: &str) {
        if self.trace.file.is_none() {
            return;
        }
        if event.starts_with("left-down") || event == "native-left-down" {
            self.trace.drag += 1;
            self.trace.sample = [None; 2];
        }
        if event == "frame" {
            if self.trace.frames == 0 {
                return;
            }
            self.trace.frames -= 1;
        } else {
            self.trace.frames = 3;
        }
        let now = Instant::now();
        if matches!(event, "move-left" | "frame" | "native-move-left") {
            let sample = &mut self.trace.sample[usize::from(event == "frame")];
            if sample.is_some_and(|t| now.duration_since(t).as_millis() < 20) {
                return;
            }
            *sample = Some(now);
        } else {
            self.trace.sample = [None; 2];
        }
        let g = &self.gesture;
        let mode = if self.controls.edit.is_some() {
            "edit"
        } else if self.pan_origin.is_some() {
            "pan"
        } else if g.resizing {
            "resize"
        } else if g.start.is_some() {
            "create"
        } else if self.stroke.is_some() {
            "paint"
        } else if self.last.is_some() {
            "view"
        } else {
            "idle"
        };
        let xy = self.controls.cursor;
        let delta = g.start.map(|(p, _)| [xy[0] - p[0], xy[1] - p[1]]);
        let actual = self.ring.as_ref().map(|r| r.radii);
        let display = self.controls.display.as_ref().map(|r| r.radii);
        let ratio = self
            .ring
            .as_ref()
            .zip(g.previous.as_ref())
            .filter(|_| g.resizing)
            .map(|(r, p)| r.radii[0] / p.radii[0]);
        let axis = match g.resize_axis {
            Some(0) => "X",
            Some(_) => "Y",
            None => "-",
        };
        let line = format!(
            "+{}ms #{} {event} {} held={} mode={mode} dragging={} pending={} brush={} xy={xy:.4?} delta={delta:.4?} axis={axis} scale={ratio:.4?} actual={actual:.6?} display={display:.6?} attached={} dirty={}\n",
            now.duration_since(self.trace.start).as_millis(),
            self.trace.drag,
            button_state(),
            g.held,
            g.dragging,
            self.pending_click,
            self.brushing,
            self.controls.attached,
            self.dirty
        );
        if let Some(f) = self.trace.file.as_mut()
            && let Err(e) = f.write_all(line.as_bytes())
        {
            eprintln!("partition trace write: {e}");
            self.trace.file = None;
        }
    }
}

#[cfg(windows)]
fn button_state() -> String {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyState(key: i32) -> i16;
    }
    // SAFETY: query only S and left-button state in this UI thread's message queue.
    let (s, left) = unsafe { (GetKeyState(0x53) < 0, GetKeyState(1) < 0) };
    format!("win_s={s} win_left={left}")
}
#[cfg(not(windows))]
fn button_state() -> String {
    String::new()
}

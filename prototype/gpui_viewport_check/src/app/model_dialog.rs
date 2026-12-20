//! Isolate the Windows shell dialog: a shell extension fault must not kill GPUI.
use std::path::{Path, PathBuf};

// Only fixed code goes on the command line. Paths travel through the environment
// and UTF-8 stdout, never through PowerShell string interpolation.
const PICKER: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition @'
public class StudioOwner : System.Windows.Forms.IWin32Window {
    public System.IntPtr Handle { get; set; }
}
'@
$owner = New-Object StudioOwner
$owner.Handle = [IntPtr]([long]$env:MBS_PICKER_OWNER)
$dialog = New-Object System.Windows.Forms.OpenFileDialog
$dialog.Title = '打开 GLB 模型'
$dialog.Filter = 'GLB 模型 (*.glb)|*.glb'
$dialog.CheckFileExists = $true
$dialog.InitialDirectory = $env:MBS_PICKER_DIR
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
try {
    $choice = $dialog.ShowDialog($owner)
    if ($choice -eq [System.Windows.Forms.DialogResult]::OK) {
        [Console]::WriteLine($dialog.FileName)
    } else {
        [Console]::WriteLine('')
    }
    [Console]::Out.Flush()
} finally {
    $dialog.Dispose()
}
"#;

type Choice = Result<Option<PathBuf>, String>;

#[derive(Default)]
pub(super) struct Dialog {
    rx: Option<std::sync::mpsc::Receiver<Choice>>,
    pub(super) fallback: Option<String>,
}

impl Dialog {
    pub(super) fn pending(&self) -> bool {
        self.rx.is_some()
    }

    pub(super) fn start(&mut self, dir: PathBuf, owner: isize) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("glb-dialog".into())
            .spawn(move || match launch(&dir, owner) {
                Ok(mut child) => {
                    // Shell extensions can keep stdout open after the dialog closes.
                    // Deliver one line before waiting for PowerShell to exit.
                    let result = child
                        .stdout
                        .take()
                        .ok_or_else(|| "文件对话框缺少输出管道".to_owned())
                        .and_then(|out| read_choice(std::io::BufReader::new(out)));
                    let _ = tx.send(result);
                    let _ = child.wait();
                }
                Err(error) => {
                    let _ = tx.send(Err(error));
                }
            })
            .map_err(|e| e.to_string())?;
        self.rx = Some(rx);
        Ok(())
    }

    pub(super) fn poll(&mut self) -> Option<Choice> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.rx.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("文件选择任务意外中断".into()),
        };
        self.rx = None;
        Some(result)
    }
}

fn read_choice(mut reader: impl std::io::BufRead) -> Choice {
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let line = line.strip_suffix('\n').ok_or("文件对话框未返回完整结果")?;
    selection(line.trim_end_matches('\r').as_bytes().to_vec())
}

fn launch(dir: &Path, owner: isize) -> Result<std::process::Child, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let root = std::env::var_os("SystemRoot").ok_or("缺少 SystemRoot")?;
    let shell = PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    Command::new(shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            PICKER,
        ])
        .env("MBS_PICKER_DIR", shell_dir(dir))
        .env("MBS_PICKER_OWNER", owner.to_string())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW: hide only the console.
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())
}

fn shell_dir(dir: &Path) -> String {
    let dir = dir.to_string_lossy();
    if let Some(share) = dir.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    dir.strip_prefix(r"\\?\").unwrap_or(&dir).to_owned()
}

fn selection(bytes: Vec<u8>) -> Result<Option<PathBuf>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(String::from_utf8(bytes).map_err(|e| e.to_string())?);
    if path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
    {
        Ok(Some(path))
    } else {
        Err("请选择 .glb 文件".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_unlocks_before_worker_exits_and_next_selection_is_delivered_once() {
        let mut dialog = Dialog::default();
        for line in ["\r\n", "\n", "D:\\人物.glb\r\n"] {
            let (tx, rx) = std::sync::mpsc::channel();
            dialog.rx = Some(rx);
            assert!(dialog.poll().is_none() && dialog.pending());
            tx.send(read_choice(line.as_bytes())).unwrap();
            let expected = (!line.trim().is_empty()).then(|| PathBuf::from(line.trim()));
            assert_eq!(dialog.poll(), Some(Ok(expected)));
            assert!(!dialog.pending() && dialog.poll().is_none());
            drop(tx);
        }
    }

    #[test]
    fn broken_reply_or_worker_disconnect_releases_dialog() {
        for bytes in [Some(&b""[..]), Some(&b"partial"[..]), None] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut dialog = Dialog {
                rx: Some(rx),
                ..Default::default()
            };
            if let Some(line) = bytes {
                tx.send(read_choice(line)).unwrap();
            }
            drop(tx);
            assert!(matches!(dialog.poll(), Some(Err(_))));
            assert!(!dialog.pending());
        }
    }

    #[test]
    fn accepts_other_drives_and_unicode_but_not_other_formats() {
        let path = r"E:\人物 & 素材\角色 1.GLB";
        assert_eq!(
            selection(path.as_bytes().to_vec()).unwrap(),
            Some(path.into())
        );
        assert_eq!(selection(vec![]).unwrap(), None);
        assert!(selection(br"D:\other.txt".to_vec()).is_err());
        assert!(selection(b"relative.glb".to_vec()).is_err());
    }

    #[test]
    fn shell_accepts_canonical_drive_and_share_paths() {
        assert_eq!(shell_dir(Path::new(r"\\?\D:\模型")), r"D:\模型");
        assert_eq!(shell_dir(Path::new(r"\\?\UNC\host\share")), r"\\host\share");
    }
}

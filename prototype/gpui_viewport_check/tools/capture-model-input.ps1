param(
  [string]$Exe = "D:\code\model-bones-studio\prototype\gpui_viewport_check\target\debug\gpui_viewport_check.exe",
  [string]$Model = "D:\code\course\人物2\role-1.glb",
  [string]$Out = "D:\code\model-bones-studio\prototype\gpui_viewport_check\artifacts\role-1-opened.png",
  [int]$WaitSeconds = 75
)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Cap2 {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
"@
$env:STUDIO_WINDOW_SIZE = "1200x740"
$logOut = Join-Path (Split-Path $Out) "role1-capture-out.txt"
$logErr = Join-Path (Split-Path $Out) "role1-capture-err.txt"
$proc = Start-Process -FilePath $Exe -ArgumentList @("--input", $Model) -PassThru -RedirectStandardOutput $logOut -RedirectStandardError $logErr
$handle = [IntPtr]::Zero
for ($i = 0; $i -lt 80; $i++) {
  Start-Sleep -Milliseconds 250
  $proc.Refresh()
  if ($proc.HasExited) { throw "process exited early with $($proc.ExitCode)" }
  if ($proc.MainWindowHandle -ne 0) { $handle = $proc.MainWindowHandle; break }
}
if ($handle -eq [IntPtr]::Zero) { throw "no main window appeared" }
[Cap2]::ShowWindow($handle, 9) | Out-Null
[Cap2]::MoveWindow($handle, 0, 0, 1200, 740, $true) | Out-Null
[Cap2]::SetWindowPos($handle, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[Cap2]::SetForegroundWindow($handle) | Out-Null
Start-Sleep -Seconds $WaitSeconds
$rect = New-Object Cap2+RECT
[Cap2]::GetWindowRect($handle, [ref]$rect) | Out-Null
$bmp = New-Object System.Drawing.Bitmap ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)))
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output ("captured " + $Out)
$proc.CloseMainWindow() | Out-Null
Start-Sleep -Milliseconds 800
if (-not $proc.HasExited) { $proc.Kill() }

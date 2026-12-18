# Screenshot the Studio inspector for visual verification (§9).
#
# Release build only: the dev build needs ~2 minutes for its first frame, so it
# gets minimized (and the capture lands on whatever the user has in front).
# Resize happens *after* the first frame, otherwise GPUI keeps painting at the
# old logical size and the right-hand panel ends up outside the capture.
param(
  [string]$Exe = "D:\code\model-bones-studio\prototype\gpui_viewport_check\target\release\gpui_viewport_check.exe",
  [string]$Out = "D:\code\model-bones-studio\prototype\gpui_viewport_check\artifacts\inspector-check.png",
  [int]$Width = 1400,
  [int]$Height = 800,
  [int]$FirstFrameSeconds = 12,
  [int]$RelayoutSeconds = 3,
  [switch]$Preview,
  [switch]$Annotation,
  [switch]$KeepOpen
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinCap {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
}
"@

if ($Annotation) { $env:STUDIO_UI_PREVIEW = "annotation" } elseif ($Preview) { $env:STUDIO_UI_PREVIEW = "1" } else { Remove-Item Env:STUDIO_UI_PREVIEW -ErrorAction SilentlyContinue }

$proc = Start-Process -FilePath $Exe -PassThru
$handle = [IntPtr]::Zero
for ($i = 0; $i -lt 80; $i++) {
  Start-Sleep -Milliseconds 300
  $proc.Refresh()
  if ($proc.HasExited) { throw "process exited early with $($proc.ExitCode)" }
  if ($proc.MainWindowHandle -ne 0) { $handle = $proc.MainWindowHandle; break }
}
if ($handle -eq [IntPtr]::Zero) { throw "no main window appeared" }

# Let the first frame (model textures) land before touching the window size.
Start-Sleep -Seconds $FirstFrameSeconds
[WinCap]::ShowWindow($handle, 9) | Out-Null
[WinCap]::MoveWindow($handle, 0, 0, $Width, $Height, $true) | Out-Null
[WinCap]::SetForegroundWindow($handle) | Out-Null
Start-Sleep -Seconds $RelayoutSeconds

$rect = New-Object WinCap+RECT
[WinCap]::GetWindowRect($handle, [ref]$rect) | Out-Null
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
Write-Output ("window: {0},{1} {2}x{3}" -f $rect.Left, $rect.Top, $w, $h)

$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size $w, $h))
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output "captured $Out"

if (-not $KeepOpen) {
  $proc.CloseMainWindow() | Out-Null
  Start-Sleep -Milliseconds 800
  if (-not $proc.HasExited) { $proc.Kill() }
}

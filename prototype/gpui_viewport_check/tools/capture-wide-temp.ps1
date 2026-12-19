param(
  [string]$Exe = "D:\code\model-bones-studio\prototype\gpui_viewport_check\target\debug\gpui_viewport_check.exe",
  [string]$Out = "D:\code\model-bones-studio\prototype\gpui_viewport_check\artifacts\wide-viewport-fill.png",
  [int]$WaitSeconds = 20,
  [int]$Width = 1200,
  [int]$Height = 800
)

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WideCap {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
"@

$env:STUDIO_WINDOW_SIZE = "$($Width)x$($Height)"
$proc = Start-Process -FilePath $Exe -PassThru
$handle = [IntPtr]::Zero
for ($i = 0; $i -lt 80; $i++) {
  Start-Sleep -Milliseconds 250
  $proc.Refresh()
  if ($proc.HasExited) { throw "process exited early with $($proc.ExitCode)" }
  if ($proc.MainWindowHandle -ne 0) { $handle = $proc.MainWindowHandle; break }
}
if ($handle -eq [IntPtr]::Zero) { throw "no main window appeared" }
[WideCap]::ShowWindow($handle, 9) | Out-Null
[WideCap]::MoveWindow($handle, 0, 0, $Width, $Height, $true) | Out-Null
# Keep the app above other windows for the whole capture.
[WideCap]::SetWindowPos($handle, [IntPtr](-1), 0, 0, 0, 0, 0x0003) | Out-Null
[WideCap]::SetForegroundWindow($handle) | Out-Null
Start-Sleep -Seconds $WaitSeconds

$rect = New-Object WideCap+RECT
[WideCap]::GetWindowRect($handle, [ref]$rect) | Out-Null
$bmp = New-Object System.Drawing.Bitmap ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)))
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output ("captured {0} ({1}x{2})" -f $Out, ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top))
$proc.CloseMainWindow() | Out-Null
Start-Sleep -Milliseconds 800
if (-not $proc.HasExited) { $proc.Kill() }

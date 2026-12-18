# Launch the Studio build, wait for the first GPU frame, capture the screen, close it.
param(
  [string]$Exe = "D:\code\model-bones-studio\prototype\gpui_viewport_check\target\debug\gpui_viewport_check.exe",
  [string]$Out = "D:\code\model-bones-studio\prototype\gpui_viewport_check\artifacts\object-tree-check.png",
  [int]$WaitSeconds = 16,
  [int]$Width = 1500,
  [int]$Height = 830,
  [switch]$KeepOpen
)

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
}
"@

$proc = Start-Process -FilePath $Exe -PassThru
$handle = [IntPtr]::Zero
for ($i = 0; $i -lt 60; $i++) {
  Start-Sleep -Milliseconds 300
  $proc.Refresh()
  if ($proc.HasExited) { throw "process exited early with $($proc.ExitCode)" }
  if ($proc.MainWindowHandle -ne 0) { $handle = $proc.MainWindowHandle; break }
}
if ($handle -eq [IntPtr]::Zero) { throw "no main window appeared" }
[Win]::ShowWindow($handle, 9) | Out-Null   # restore: a maximized window here is
                                           # wider than the 1536x864 screen, which
                                           # pushes the inspector off the capture
[Win]::MoveWindow($handle, 0, 0, $Width, $Height, $true) | Out-Null
[Win]::SetForegroundWindow($handle) | Out-Null
Start-Sleep -Seconds $WaitSeconds

$rect = New-Object Win+RECT
[Win]::GetWindowRect($handle, [ref]$rect) | Out-Null
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
Write-Output ("window: {0},{1} {2}x{3}   screen: {4}x{5}" -f $rect.Left, $rect.Top, ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top), $screen.Width, $screen.Height)

# Capture the whole primary screen: DPI scaling can put part of a maximized
# window outside the rect CopyFromScreen reports for the window itself.
$bmp = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($screen.X, $screen.Y, 0, 0, (New-Object System.Drawing.Size $screen.Width, $screen.Height))
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output "captured $Out ($($screen.Width) x $($screen.Height))"

if (-not $KeepOpen) {
  $proc.CloseMainWindow() | Out-Null
  Start-Sleep -Milliseconds 800
  if (-not $proc.HasExited) { $proc.Kill() }
}

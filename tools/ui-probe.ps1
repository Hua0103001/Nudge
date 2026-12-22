# 界面验收工具：定位 Nudge 卡片窗口、截图、模拟鼠标操作。
# 用法：. tools\ui-probe.ps1，随后可用 Find-Card / Shot / Left-Click / Right-Click / Send-Esc
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class NudgeProbe {
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static int[] Find() {
    int[] f = null;
    EnumWindows((h, p) => {
      var sb = new StringBuilder(64); GetClassName(h, sb, 64);
      if (sb.ToString() == "NudgeCardWnd") { RECT r; GetWindowRect(h, out r); f = new int[]{ r.L, r.T, r.R, r.B }; }
      return true;
    }, IntPtr.Zero);
    return f;
  }
}
'@

function Find-Card { return [NudgeProbe]::Find() }

function Shot($l, $t, $w, $h, $path) {
  $bmp = New-Object System.Drawing.Bitmap($w, $h)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($l, $t, 0, 0, $bmp.Size)
  $g.Dispose()
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

function Left-Click($x, $y) {
  [NudgeProbe]::SetCursorPos($x, $y) | Out-Null
  Start-Sleep -Milliseconds 220
  [NudgeProbe]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [NudgeProbe]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
}

function Right-Click($x, $y) {
  [NudgeProbe]::SetCursorPos($x, $y) | Out-Null
  Start-Sleep -Milliseconds 220
  [NudgeProbe]::mouse_event(0x0008, 0, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [NudgeProbe]::mouse_event(0x0010, 0, 0, 0, [IntPtr]::Zero)
}

function Send-Esc {
  [NudgeProbe]::keybd_event(0x1B, 0, 0, [IntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [NudgeProbe]::keybd_event(0x1B, 0, 2, [IntPtr]::Zero)
}

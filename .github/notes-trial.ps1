# Writes in a note as somebody would, and takes pictures of what the screen shows.
mkdir seen -Force | Out-Null
[Environment]::OSVersion.VersionString
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class U {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  public struct R { public int L, T, Right, B; } public struct P { public int X, Y; }
  public static string At(int x, int y) { var s = new StringBuilder(99); GetClassName(WindowFromPoint(new P{X=x,Y=y}), s, 99); return s.ToString(); }
}
'@
[U]::SetProcessDPIAware() | Out-Null
function Shot($name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save("$pwd\seen\$name.png"); $g.Dispose()
  # In the log too, to look at without a download.
  $m = New-Object IO.MemoryStream; $i.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
  $t = [Convert]::ToBase64String($m.ToArray())
  for ($n = 0; $n -lt $t.Length; $n += 4000) { Write-Host "picture $name $($t.Substring($n, [Math]::Min(4000, $t.Length - $n)))" }
}
function Note {
  $h = [IntPtr]::Zero
  while (($h = [U]::FindWindowEx([IntPtr]::Zero, $h, "SmoothShell", [NullString]::Value)) -ne [IntPtr]::Zero) { if ([U]::IsWindowVisible($h)) { return $h } }
}
function Press($x, $y) { [U]::SetCursorPos($x, $y) | Out-Null; sleep -m 150; [U]::mouse_event(2, 0, 0, 0, 0); sleep -m 80; [U]::mouse_event(4, 0, 0, 0, 0); sleep -m 300 }
function Where-Is { $r = New-Object U+R; [U]::GetWindowRect((Note), [ref]$r) | Out-Null; $r }

"--- desktop test"
Shot before
& .\trial\desktop-test.exe | Tee-Object -Variable said

"--- the note"
# What runs this has a window of its own, which is in the way.
$t = [U]::FindWindowEx([IntPtr]::Zero, [IntPtr]::Zero, "CASCADIA_HOSTING_WINDOW_CLASS", [NullString]::Value)
if ($t -ne [IntPtr]::Zero) { [U]::ShowWindow($t, 6) | Out-Null }
$env:SMOOTH_HOME = "$pwd\seen\home"
$p = Start-Process .\trial\smooth.exe --notes -PassThru
sleep 3
if (!(Note)) { "FAIL  no note is there; ended: $($p.HasExited) $($p.ExitCode)"; Shot nothing; exit 1 }
$r = Where-Is; "note at $($r.L),$($r.T) to $($r.Right),$($r.B)"
Press ($r.L + 80) ($r.T + 80)
[Windows.Forms.SendKeys]::SendWait("Pick up the parcel before six.{ENTER}{ENTER}Ask for the blue bag too, it is a long line that has to wrap."); sleep 1
Shot typed
# By its strip, to the left and down.
[U]::SetCursorPos($r.L + 60, $r.T + 15) | Out-Null; sleep -m 200; [U]::mouse_event(2, 0, 0, 0, 0)
1..20 | % { [U]::SetCursorPos($r.L + 60 - 15 * $_, $r.T + 15 + 8 * $_) | Out-Null; sleep -m 15 }
[U]::mouse_event(4, 0, 0, 0, 0); sleep 2
$m = Where-Is; "moved to $($m.L),$($m.T)"
Shot moved
$n = Start-Process notepad -PassThru; sleep 3; Shot program
$shell = New-Object -ComObject Shell.Application
$shell.ToggleDesktop(); sleep 2; "desktop shown, at the note: $([U]::At($m.L + 60, $m.T + 90))"; Shot desktop
$shell.ToggleDesktop(); sleep 2; Shot back
Stop-Process $n -ErrorAction Ignore
$a = (Get-Process -Id $p.Id); "after $([int]((Get-Date) - $a.StartTime).TotalSeconds) s: $([int]($a.PrivateMemorySize64 / 1MB)) MB private, $($a.TotalProcessorTime.TotalMilliseconds) ms of processor time"
$c = $a.TotalProcessorTime.TotalMilliseconds; sleep 10; $a.Refresh(); "idle for 10 s: $($a.TotalProcessorTime.TotalMilliseconds - $c) ms"
Get-Content seen\home\desk.json
# Without a goodbye, then again: everything is where it was.
Stop-Process -Id $p.Id -Force; sleep 1
$p = Start-Process .\trial\smooth.exe --notes -PassThru; sleep 3
$q = Where-Is; "back at $($q.L),$($q.T)"; Shot again
Start-Process .\trial\smooth.exe --notes -Wait; sleep 2; "ended by a second start: $($p.HasExited)"
Get-ChildItem seen\home -Recurse | % { "$($_.Name) $($_.Length)" }
if ($said -contains 'something failed') { exit 1 }
exit 0

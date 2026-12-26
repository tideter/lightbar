param([string]$Release = (Join-Path $PSScriptRoot '..\target\release'), [string]$Report, [int]$ExpectedWindowsPins = 0)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -ReferencedAssemblies System.Drawing.Common,System.Drawing.Primitives @"
using System;
using System.Runtime.InteropServices;
public static class LightbarTest {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    public static IntPtr FindByClass(string cls) { return FindWindow(cls, null); }
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    public delegate bool ChildEnumerator(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hwnd, ChildEnumerator callback, IntPtr data);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder text, int length);
    public static IntPtr FilenameEdit(IntPtr window) {
        IntPtr found = IntPtr.Zero;
        int bottom = int.MinValue;
        EnumChildWindows(window, delegate(IntPtr child, IntPtr arg) {
            var name = new System.Text.StringBuilder(80);
            Rect r;
            if (GetClassName(child, name, 80) > 0 && name.ToString() == "Edit" && IsWindowVisible(child)
                && GetWindowRect(child, out r) && r.Top > bottom) {
                found = child;
                bottom = r.Top;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hwnd, uint message, IntPtr wp, string text);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint first, uint second, bool attach);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    public static int CountColor(System.Drawing.Bitmap image, int argb) {
        int count = 0;
        for (int y = 3; y < image.Height; y += 7)
            for (int x = 3; x < image.Width; x += 7)
                if (image.GetPixel(x, y).ToArgb() == argb) count++;
        return count;
    }
    public static Point FindColor(System.Drawing.Bitmap image, int argb) {
        for (int y = 3; y < image.Height; y += 7)
            for (int x = 3; x < image.Width; x += 7)
                if (image.GetPixel(x, y).ToArgb() == argb) return new Point { X = x, Y = y };
        return new Point { X = -1, Y = -1 };
    }
    public static bool Activate(IntPtr hwnd) {
        if (SetForegroundWindow(hwnd)) return true;
        uint ignored;
        uint foreground = GetWindowThreadProcessId(GetForegroundWindow(), out ignored);
        uint current = GetCurrentThreadId();
        if (foreground == 0 || current == foreground) return BringWindowToTop(hwnd);
        bool attached = AttachThreadInput(current, foreground, true);
        try { return BringWindowToTop(hwnd) && SetForegroundWindow(hwnd); }
        finally { if (attached) AttachThreadInput(current, foreground, false); }
    }
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, int flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] public static extern uint GetPixel(IntPtr dc, int x, int y);
    [DllImport("gdi32.dll")] public static extern IntPtr CreateRectRgn(int left, int top, int right, int bottom);
    [DllImport("user32.dll")] public static extern int GetWindowRgn(IntPtr hwnd, IntPtr rgn);
    [DllImport("gdi32.dll")] public static extern int GetRgnBox(IntPtr rgn, out Rect rect);
    [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr obj);
}
"@

$null = [LightbarTest]::SetProcessDpiAwarenessContext([IntPtr](-4))
$Zero = [IntPtr]::Zero
$Passed = [Collections.Generic.List[string]]::new()
function Wait-Until([string]$Name, [scriptblock]$Condition, [int]$Timeout = 6500) {
    $Clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        [Windows.Forms.Application]::DoEvents()
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 25
    } while ($Clock.ElapsedMilliseconds -lt $Timeout)
    throw "$Name timed out"
}
function Pass([string]$Name) {
    $Passed.Add($Name)
    Write-Output "PASS $Name"
}
function Bounds([IntPtr]$Window) {
    $Rect = New-Object LightbarTest+Rect
    $null = [LightbarTest]::GetWindowRect($Window, [ref]$Rect)
    $Rect
}
function Region([IntPtr]$Window) {
    $Region = [LightbarTest]::CreateRectRgn(0, 0, 0, 0)
    $Rect = New-Object LightbarTest+Rect
    try {
        $null = [LightbarTest]::GetWindowRgn($Window, $Region)
        $null = [LightbarTest]::GetRgnBox($Region, [ref]$Rect)
        $Rect
    } finally { $null = [LightbarTest]::DeleteObject($Region) }
}
function Click-Control([IntPtr]$Window, [int]$Id) {
    $Control = [LightbarTest]::GetDlgItem($Window, $Id)
    if ($Control -eq $Zero) { throw "Missing control $Id" }
    $null = [LightbarTest]::PostMessage($Control, 0x00F5, $Zero, $Zero)
}
function Set-Control([IntPtr]$Window, [int]$Id, [string]$Value) {
    $Control = [LightbarTest]::GetDlgItem($Window, $Id)
    if ($Control -eq $Zero) { throw "Missing edit $Id" }
    $null = [LightbarTest]::SendMessage($Control, 0x000C, $Zero, $Value)
}
function Choose-SettingsFile([IntPtr]$Window, [int]$Id, [string]$Title, [string]$Path) {
    Click-Control $Window $Id
    Wait-Until $Title { [LightbarTest]::FindWindow('#32770', $Title) -ne $Zero }
    $Dialog = [LightbarTest]::FindWindow('#32770', $Title)
    Wait-Until 'file dialog filename field' { [LightbarTest]::FilenameEdit($Dialog) -ne $Zero }
    $Edit = [LightbarTest]::FilenameEdit($Dialog)
    $null = [LightbarTest]::SendMessage($Edit, 0x000C, $Zero, $Path)
    Click-Control $Dialog 1
    Wait-Until 'file dialog closes' { ![LightbarTest]::IsWindowVisible($Dialog) }
}
function Key([byte]$Key, [bool]$Up = $false) {
    [LightbarTest]::keybd_event($Key, 0, $(if ($Up) { 2 } else { 0 }), [UIntPtr]::Zero)
}
function Stroke([byte]$Key) { Key $Key; Key $Key $true }
function Click-At([int]$X, [int]$Y) {
    $null = [LightbarTest]::SetCursorPos($X, $Y)
    [LightbarTest]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [LightbarTest]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Stop-Bar {
    $Window = [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    if ($Window -eq $Zero) { return }
    [uint32]$Owner = 0
    $null = [LightbarTest]::GetWindowThreadProcessId($Window, [ref]$Owner)
    $Process = Get-Process -Id $Owner -ErrorAction SilentlyContinue
    $null = [LightbarTest]::PostMessage($Window, 0x0010, $Zero, $Zero)
    Wait-Until 'Lightbar exit' {
        [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar') -eq $Zero -and (!$Process -or $Process.HasExited)
    } 12000
}
function Write-Preferences([hashtable]$Values) {
    $Values | ConvertTo-Json | Set-Content -LiteralPath $ConfigPath -Encoding ascii
    $Window = [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    if ($Window -ne $Zero) {
        $null = [LightbarTest]::PostMessage($Window, 0x8039, $Zero, $Zero)
    }
}
function Fixture([string]$Title, [Drawing.Color]$Color, [int]$X, [int]$Y) {
    $Form = [Windows.Forms.Form]::new()
    $Form.Text = $Title
    $Form.BackColor = $Color
    $Form.StartPosition = 'Manual'
    $Form.Location = [Drawing.Point]::new($X, $Y)
    $Form.Size = [Drawing.Size]::new(470, 310)
    $Form.Show()
    $Form
}
function Sample-Color($Rect, [Drawing.Color]$Color, [switch]$Position) {
    $Width = $Rect.Right - $Rect.Left
    $Height = $Rect.Bottom - $Rect.Top
    if ($Width -le 0 -or $Height -le 0) { return 0 }
    $Image = [Drawing.Bitmap]::new($Width, $Height)
    $Graphics = [Drawing.Graphics]::FromImage($Image)
    try {
        $Graphics.CopyFromScreen($Rect.Left, $Rect.Top, 0, 0, $Image.Size)
        if ($Position) { [LightbarTest]::FindColor($Image, $Color.ToArgb()) }
        else { [LightbarTest]::CountColor($Image, $Color.ToArgb()) }
    } finally {
        $Graphics.Dispose()
        $Image.Dispose()
    }
}

$Executable = (Resolve-Path (Join-Path $Release 'lightbar.exe')).Path
$Settings = (Resolve-Path (Join-Path $Release 'lightbar-settings.exe')).Path
$Previous = @(Get-CimInstance Win32_Process -Filter "Name='lightbar.exe'" | Where-Object { $_.CommandLine -notmatch ' --watchdog ' })
$SavedAppData = $env:APPDATA
$SavedMarker = $env:LIGHTBAR_OUTSIDE_PACKAGE
$SavedCursor = New-Object LightbarTest+Point
$null = [LightbarTest]::GetCursorPos([ref]$SavedCursor)
$Profile = Join-Path $env:TEMP ('Lightbar-smoke-' + [guid]::NewGuid().ToString())
$TaskDir = Join-Path $Profile 'Lightbar'
$null = New-Item $TaskDir -ItemType Directory
Set-Content (Join-Path $TaskDir 'monitors.txt') 'new=1' -Encoding ascii
$ConfigPath = Join-Path $TaskDir 'taskbar.json'
$Primary = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$AllScreens = [Windows.Forms.Screen]::AllScreens
$SettingsProcess = $null
$One = $null
$Two = $null
$Fullscreen = $null
$SettingsWindow = $Zero
$Bar = $Zero
$Preferences = @{AutoHide = 1; Height = 58; StartWidth = 48; Switcher = $true}
$Failure = $null
try {
    Stop-Bar
    $env:APPDATA = $Profile
    $env:LIGHTBAR_OUTSIDE_PACKAGE = '1'
    Write-Preferences $Preferences
    $BarProcess = Start-Process $Executable -PassThru
    Wait-Until 'taskbar takeover' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')) }
    $Bar = [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    $Dpi = [LightbarTest]::GetDpiForWindow($Bar)
    $OriginalSize = [Math]::Round(58 * $Dpi / 96)
    Wait-Until 'configured taskbar height' { $R = Bounds $Bar; $R.Bottom - $R.Top -eq $OriginalSize }
    Pass 'Taskbar takeover and configurable height'
    if ($ExpectedWindowsPins -gt 0) {
        $PinPath = Join-Path $TaskDir 'taskbar.txt'
        Wait-Until 'Windows pins imported' {
            (Test-Path -LiteralPath $PinPath) -and @(Get-Content -LiteralPath $PinPath).Count -eq $ExpectedWindowsPins
        }
        Pass "Imported $ExpectedWindowsPins Windows taskbar pins"
    }
    Wait-Until 'taskbar at monitor bottom' { (Bounds $Bar).Bottom -eq $Primary.Bottom }
    Pass 'Taskbar settles flush with the bottom screen edge'
    $Secondary = $Zero
    if ($AllScreens.Count -gt 1) {
        Wait-Until 'secondary monitor bar' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarSecondary')) }
        $Secondary = [LightbarTest]::FindByClass('LightbarSecondary')
        $SecondaryDpi = [LightbarTest]::GetDpiForWindow($Secondary)
        $SecondSize = [Math]::Round(58 * $SecondaryDpi / 96)
        Wait-Until 'secondary taskbar DPI scaling' { $R = Bounds $Secondary; $R.Bottom - $R.Top -eq $SecondSize }
        Pass "Secondary taskbar scales to $SecondaryDpi DPI"
    }

    $Docked = Bounds $Bar
    $X = $Docked.Left + [Math]::Round(20 * $Dpi / 96)
    $Y = [int](($Docked.Top + $Docked.Bottom) / 2)
    Wait-Until 'left Start receives pointer input' {
        $Point = New-Object LightbarTest+Point
        $Point.X = $X
        $Point.Y = $Y
        [LightbarTest]::WindowFromPoint($Point) -eq $Bar
    }
    $Local = [IntPtr]((($Y - $Docked.Top) -shl 16) -bor ($X - $Docked.Left))
    $null = [LightbarTest]::PostMessage($Bar, 0x0202, $Zero, $Local)
    Wait-Until 'Start on the far left' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarStart')) }
    $null = [LightbarTest]::PostMessage($Bar, 0x0202, $Zero, $Local)
    Wait-Until 'Start closes' { ![LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarStart')) }
    Pass 'Start button opens and closes from the left edge'

    $FirstColor = [Drawing.Color]::FromArgb(19, 201, 111)
    $SecondColor = [Drawing.Color]::FromArgb(182, 63, 194)
    $One = Fixture 'Lightbar test window one' $FirstColor ($Primary.Left + 105) ($Primary.Top + 85)
    $Two = Fixture 'Lightbar test window two' $SecondColor ($Primary.Left + 535) ($Primary.Top + 155)
    $One.WindowState = 'Maximized'
    Wait-Until 'maximized work area' { $R = Bounds $One.Handle; $R.Bottom -le (Bounds $Bar).Top + 12 }
    $One.WindowState = 'Normal'
    Pass 'A maximized window respects the permanent bar'

    $SettingsProcess = Start-Process $Settings -PassThru
    Wait-Until 'settings window' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarSettingsWindow')) }
    $SettingsWindow = [LightbarTest]::FindByClass('LightbarSettingsWindow')
    foreach ($Category in 100..108) {
        Click-Control $SettingsWindow $Category
    }
    Click-Control $SettingsWindow 102
    Wait-Until 'height setting is visible' { [LightbarTest]::GetDlgItem($SettingsWindow, 207) -ne $Zero }
    Set-Control $SettingsWindow 207 '72'
    Wait-Until 'height autosave' { (Get-Content $ConfigPath -Raw | ConvertFrom-Json).Height -eq 72 }
    $ChangedSize = [Math]::Round(72 * $Dpi / 96)
    Wait-Until 'live bar resize' { $R = Bounds $Bar; $R.Bottom - $R.Top -eq $ChangedSize }
    $ExportPath = Join-Path $TaskDir 'exported-test.json'
    Choose-SettingsFile $SettingsWindow 502 'Export Lightbar settings' $ExportPath
    Wait-Until 'settings export contains saved height' { (Test-Path $ExportPath) -and (Get-Content $ExportPath -Raw | ConvertFrom-Json).Height -eq 72 }
    Set-Control $SettingsWindow 207 '67'
    Wait-Until 'settings changed after export' { (Get-Content $ConfigPath -Raw | ConvertFrom-Json).Height -eq 67 }
    Choose-SettingsFile $SettingsWindow 501 'Import Lightbar settings' $ExportPath
    Wait-Until 'settings import restores exported height' { (Get-Content $ConfigPath -Raw | ConvertFrom-Json).Height -eq 72 }
    Pass 'Settings export and import through native file dialogs'
    $null = [LightbarTest]::PostMessage($SettingsWindow, 0x10, $Zero, $Zero)
    Wait-Until 'settings process exit' { $SettingsProcess.Refresh(); $SettingsProcess.HasExited }
    $SettingsProcess = Start-Process $Settings -PassThru
    Wait-Until 'settings reopen' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarSettingsWindow')) }
    $SettingsWindow = [LightbarTest]::FindByClass('LightbarSettingsWindow')
    Click-Control $SettingsWindow 102
    Wait-Until 'height reset control' { [LightbarTest]::GetDlgItem($SettingsWindow, 307) -ne $Zero }
    Click-Control $SettingsWindow 307
    Wait-Until 'individual reset persisted' { (Get-Content $ConfigPath -Raw | ConvertFrom-Json).Height -eq 0 }
    $null = [LightbarTest]::PostMessage($SettingsWindow, 0x10, $Zero, $Zero)
    Wait-Until 'settings exits after reset' { $SettingsProcess.Refresh(); $SettingsProcess.HasExited }
    Pass 'Native settings autosave, live apply, reopening, individual reset and process exit'

    $Preferences.Floating = $true
    $Preferences.Radius = 12
    $Preferences.AutoHide = 2
    $Preferences.RevealDelay = 170
    $Preferences.HideDelay = 170
    $Preferences.SlideDuration = 110
    $null = [LightbarTest]::SetCursorPos(($Primary.Left + 200), ($Primary.Top + 150))
    Write-Preferences $Preferences
    Wait-Until 'hidden floating bar leaves an edge strip' { (Bounds $Bar).Top -ge $Primary.Bottom - 2 }
    $null = [LightbarTest]::SetCursorPos(($Primary.Left + 200), ($Primary.Bottom - 1))
    Start-Sleep -Milliseconds 70
    if ((Bounds $Bar).Top -lt $Primary.Bottom - 2) { throw 'Bar revealed before configured delay' }
    Wait-Until 'screen-edge reveal' { (Bounds $Bar).Top -lt $Primary.Bottom - 35 }
    Wait-Until 'rounded floating region' { (Region $Bar).Left -gt 0 }
    $null = [LightbarTest]::SetCursorPos(($Primary.Left + 200), ($Primary.Top + 150))
    Wait-Until 'hide after leaving' { (Bounds $Bar).Top -ge $Primary.Bottom - 2 }
    Pass 'Floating auto-hide, delayed edge reveal, rounded region and hide after leave'

    $Fullscreen = Fixture 'Lightbar test borderless fullscreen' ([Drawing.Color]::Navy) $Primary.Left $Primary.Top
    $Fullscreen.FormBorderStyle = 'None'
    $Fullscreen.Bounds = $Primary
    $Fullscreen.TopMost = $true
    $null = [LightbarTest]::SetWindowPos($Fullscreen.Handle, [IntPtr](-1), $Primary.Left, $Primary.Top, $Primary.Width, $Primary.Height, 0x0060)
    $null = [LightbarTest]::Activate($Fullscreen.Handle)
    Wait-Until 'fullscreen foreground covers monitor' {
        $R = Bounds $Fullscreen.Handle
        [LightbarTest]::GetForegroundWindow() -eq $Fullscreen.Handle -and
        $R.Left -le $Primary.Left -and $R.Top -le $Primary.Top -and $R.Right -ge $Primary.Right -and $R.Bottom -ge $Primary.Bottom
    }
    Wait-Until 'fullscreen hides bar' { ![LightbarTest]::IsWindowVisible($Bar) }
    if ($Secondary -ne $Zero -and ![LightbarTest]::IsWindowVisible($Secondary)) { throw 'Fullscreen hid an unrelated monitor bar' }
    $null = [LightbarTest]::SetCursorPos(($Primary.Left + 195), ($Primary.Bottom - 1))
    Start-Sleep -Milliseconds 620
    if ([LightbarTest]::IsWindowVisible($Bar)) { throw 'Fullscreen edge exposed the taskbar' }
    $Preferences.FullscreenReveal = $true
    Write-Preferences $Preferences
    Wait-Until 'fullscreen reveal opt-in' { [LightbarTest]::IsWindowVisible($Bar) -and (Bounds $Bar).Top -lt $Primary.Bottom - 30 }
    $Preferences.FullscreenReveal = $false
    Write-Preferences $Preferences
    Wait-Until 'fullscreen hide returns' { ![LightbarTest]::IsWindowVisible($Bar) }
    $Fullscreen.Close()
    Wait-Until 'taskbar returns on fullscreen exit' { [LightbarTest]::IsWindowVisible($Bar) }
    Pass 'Borderless fullscreen suppression, explicit opt-in and recovery'

    $Preferences.AutoHide = 1
    $Preferences.Floating = $false
    Write-Preferences $Preferences
    $null = [LightbarTest]::Activate($One.Handle)
    Wait-Until 'first fixture foreground' { [LightbarTest]::GetForegroundWindow() -eq $One.Handle }
    Key 0x12
    Stroke 0x09
    Wait-Until 'Alt+Tab overlay' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarWindowSwitcher')) }
    $Overlay = [LightbarTest]::FindByClass('LightbarWindowSwitcher')
    Pass 'Keyboard shortcut opens the custom switcher'
    Wait-Until 'live thumbnail first frame' { (Sample-Color (Bounds $Overlay) $SecondColor) -gt 8 }
    $NewColor = [Drawing.Color]::FromArgb(231, 122, 34)
    $Two.BackColor = $NewColor
    $Two.Refresh()
    Wait-Until 'DWM thumbnail updates live' { (Sample-Color (Bounds $Overlay) $NewColor) -gt 8 }
    Pass 'Live DWM thumbnail changes while the switcher is open'
    $Rect = Bounds $Overlay
    $Card = Sample-Color $Rect $NewColor -Position
    $PitchX = [Math]::Round(324 * $Dpi / 96)
    $PitchY = [Math]::Round(232 * $Dpi / 96)
    $Gap = [Math]::Round(12 * $Dpi / 96)
    $Header = [Math]::Round(44 * $Dpi / 96)
    $Columns = [int][Math]::Floor(($Rect.Right - $Rect.Left - $Gap) / $PitchX)
    $Column = [int][Math]::Floor(($Card.X - $Gap) / $PitchX)
    $Row = [int][Math]::Floor(($Card.Y - $Gap - $Header) / $PitchY)
    $CardIndex = $Row * $Columns + $Column
    if ($CardIndex -lt 0) { throw 'Could not locate the second fixture card' }
    Stroke 0x27
    Stroke 0x25
    $Direction = if ($CardIndex -eq 0) { 0x25 } else { 0x27 }
    for ($Step = 0; $Step -lt [Math]::Abs($CardIndex - 1); $Step++) { Stroke $Direction }
    Key 0x12 $true
    Wait-Until 'overlay closes after selection' { ![LightbarTest]::IsWindowVisible($Overlay) }
    Wait-Until "selected window activates" { [LightbarTest]::GetForegroundWindow() -eq $Two.Handle }

    Pass 'Directional navigation and Alt-release activation'
    Key 0x12
    Stroke 0x09
    Wait-Until 'overlay reopens' { [LightbarTest]::IsWindowVisible($Overlay) }
    Stroke 0x1B
    Key 0x12 $true
    Wait-Until 'Escape closes overlay' { ![LightbarTest]::IsWindowVisible($Overlay) }
    if ([LightbarTest]::GetForegroundWindow() -ne $Two.Handle) { throw 'Escape changed the foreground window' }

    Key 0x12
    Stroke 0x09
    Wait-Until 'overlay opens for mouse selection' { [LightbarTest]::IsWindowVisible($Overlay) }
    $Rect = Bounds $Overlay
    $Card = Sample-Color $Rect $FirstColor -Position
    if ($Card.X -lt 0) { throw 'Could not locate the first fixture card' }
    $Click = [IntPtr](($Card.Y -shl 16) -bor $Card.X)
    $null = [LightbarTest]::PostMessage($Overlay, 0x0202, $Zero, $Click)
    Key 0x12 $true
    Wait-Until 'mouse selection activates clicked card' { [LightbarTest]::GetForegroundWindow() -eq $One.Handle }
    Pass 'Alt+Tab live DWM previews, arrow keys, Alt release, Escape and mouse selection'

    $Preferences.Switcher = $false
    Write-Preferences $Preferences
    Start-Sleep -Milliseconds 180
    Key 0x12
    Stroke 0x09
    Start-Sleep -Milliseconds 350
    if ([LightbarTest]::IsWindowVisible($Overlay)) { throw 'Custom overlay still active when disabled' }
    Key 0x12 $true
    Wait-Until 'Windows applies Alt+Tab when custom overlay is off' { [LightbarTest]::GetForegroundWindow() -ne $One.Handle }
    Pass 'Native Windows Alt+Tab fallback'

    $BarProcess.Kill()
    $BarProcess.WaitForExit()
    Wait-Until 'watchdog restarted taskbar' {
        $NewBar = [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
        [uint32]$Owner = 0
        $null = [LightbarTest]::GetWindowThreadProcessId($NewBar, [ref]$Owner)
        $Owner -ne 0 -and $Owner -ne $BarProcess.Id -and [LightbarTest]::IsWindowVisible($NewBar)
    } 16000
    Pass 'Watchdog recovers from forced taskbar termination'
    Stop-Bar
    Wait-Until 'Explorer taskbar restored' {
        $Window = [LightbarTest]::FindByClass('Shell_TrayWnd')
        [LightbarTest]::IsWindowVisible($Window)
    }
    Pass 'Explorer taskbar returns after clean exit'
} catch {
    $Failure = $_.Exception.Message
    throw
} finally {
    Key 0x12 $true
    foreach ($Title in @('Export Lightbar settings', 'Import Lightbar settings')) {
        $Dialog = [LightbarTest]::FindWindow('#32770', $Title)
        if ($Dialog -ne $Zero) { $null = [LightbarTest]::PostMessage($Dialog, 0x10, $Zero, $Zero) }
    }
    if ($SettingsWindow -ne $Zero) { $null = [LightbarTest]::PostMessage($SettingsWindow, 0x10, $Zero, $Zero) }
    foreach ($Form in @($One, $Two, $Fullscreen)) {
        if ($null -ne $Form) { $Form.Dispose() }
    }
    try { Stop-Bar } finally {
        $env:APPDATA = $SavedAppData
        $env:LIGHTBAR_OUTSIDE_PACKAGE = $SavedMarker
        $null = [LightbarTest]::SetCursorPos($SavedCursor.X, $SavedCursor.Y)
        foreach ($Process in $Previous) {
            if ($Process.ExecutablePath -and (Test-Path -LiteralPath $Process.ExecutablePath)) {
                Start-Process -FilePath $Process.ExecutablePath
            }
        }
        if ($Report) {
            [pscustomobject]@{
                Checks = $Passed.ToArray()
                Failure = $Failure
                MonitorCount = $AllScreens.Count
                PrimaryDpi = $Dpi
                SecondaryDpi = $SecondaryDpi
            } | ConvertTo-Json | Set-Content -LiteralPath $Report -Encoding utf8
        }
    }
}

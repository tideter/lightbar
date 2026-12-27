param([string]$Release = (Join-Path $PSScriptRoot '..\target\release'), [string]$Report, [int]$ExpectedWindowsPins = 0)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationClient
Add-Type -ReferencedAssemblies System.Drawing.Common,System.Drawing.Primitives @"
using System;
using System.Runtime.InteropServices;
public static class LightbarTest {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct MonitorInfo { public int Size; public Rect Monitor, Work; public uint Flags; }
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
    [DllImport("user32.dll", EntryPoint="SendMessageW")] private static extern IntPtr MenuMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] private static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetMenuString(IntPtr menu, uint index, System.Text.StringBuilder text, int length, uint flags);
    [DllImport("user32.dll")] private static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint index, out Rect rect);
    public static Rect FindQuit(IntPtr popup) {
        IntPtr menu = MenuMessage(popup, 0x01E1, IntPtr.Zero, IntPtr.Zero);
        int count = GetMenuItemCount(menu);
        for (uint index = 0; index < count; index++) {
            var label = new System.Text.StringBuilder(100);
            GetMenuString(menu, index, label, label.Capacity, 0x400);
            string name = label.ToString();
            Rect rect;
            if ((name == "Quit Lightbar" || name == "Lightbar beenden") && GetMenuItemRect(IntPtr.Zero, menu, index, out rect)) return rect;
        }
        throw new InvalidOperationException("Quit Lightbar is missing from the taskbar menu.");
    }
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hwnd, uint message, IntPtr wp, string text);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern IntPtr MonitorFromPoint(Point point, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
    public static Rect WorkArea(int x, int y) {
        var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
        if (!GetMonitorInfo(MonitorFromPoint(new Point { X = x, Y = y }, 2), ref info))
            throw new InvalidOperationException("Could not read the monitor work area.");
        return info.Work;
    }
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
    public static uint ImageHash(System.Drawing.Bitmap image) {
        uint hash = 2166136261;
        for (int row = 0; row < image.Height; row++)
            for (int column = 0; column < image.Width; column++)
                hash = unchecked((hash ^ (uint)image.GetPixel(column, row).ToArgb()) * 16777619);
        return hash;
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
    [DllImport("user32.dll")] public static extern bool GetLayeredWindowAttributes(IntPtr hwnd, out uint key, out byte alpha, out uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint action, uint parameter, out int value, uint flags);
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

function Icon-Hash($Slot) {
    $Image = [Drawing.Bitmap]::new([int]$Slot.Width - 4, [int]$Slot.Height - 4)
    $Graphics = [Drawing.Graphics]::FromImage($Image)
    try {
        $Graphics.CopyFromScreen([int]$Slot.Left + 2, [int]$Slot.Top + 2, 0, 0, $Image.Size)
        [LightbarTest]::ImageHash($Image)
    } finally {
        $Graphics.Dispose()
        $Image.Dispose()
    }
}

function App-Slots($BarUi) {
    $BarUi.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) |
        Where-Object { $_.Current.AutomationId -like 'app:*' } |
        ForEach-Object { $_.Current.BoundingRectangle } | Sort-Object Left
}

function Hover-App([IntPtr]$Bar, [int]$X, [int]$Y) {
    $Rect = Bounds $Bar
    $null = [LightbarTest]::SetCursorPos($X, $Y)
    $Point = New-Object LightbarTest+Point
    $Point.X = $X
    $Point.Y = $Y
    Wait-Until 'app slot receives the pointer' { [LightbarTest]::WindowFromPoint($Point) -eq $Bar }
    $Local = [IntPtr]((($Y - $Rect.Top) -shl 16) -bor ($X - $Rect.Left))
    $null = [LightbarTest]::PostMessage($Bar, 0x0200, $Zero, $Local)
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
if ($ExpectedWindowsPins -eq 0) {
    $FixturePins = @('charmap.exe', 'msconfig.exe', 'resmon.exe') | ForEach-Object { Join-Path $env:SystemRoot "System32\$_" }
    Set-Content (Join-Path $TaskDir 'taskbar.txt') $FixturePins -Encoding ascii
}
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

    $BarUi = [System.Windows.Automation.AutomationElement]::FromHandle($Bar)
    $Slots = @(App-Slots $BarUi)
    if ($Slots.Count -ge 3) {
        $Preferences.Magnification = 70
        $Preferences.Thumbnails = $false
        $Preferences.AppIcon = 24
        $null = [LightbarTest]::SetCursorPos($Primary.Left + 200, $Primary.Top + 150)
        Write-Preferences $Preferences
        Start-Sleep -Milliseconds 250
        $Slots = @(App-Slots $BarUi)
        $LeftBefore = Icon-Hash $Slots[0]
        $RightBefore = Icon-Hash $Slots[2]
        $HoverX = [int]($Slots[1].Left + $Slots[1].Width / 2)
        $HoverY = [int]($Slots[1].Top + $Slots[1].Height / 2)
        [int]$Animations = 1
        $null = [LightbarTest]::SystemParametersInfo(0x1042, 0, [ref]$Animations, 0)
        $Samples = [Collections.Generic.HashSet[uint32]]::new()
        for ($Attempt = 0; $Attempt -lt 2; $Attempt++) {
            Hover-App $Bar $HoverX $HoverY
            $Timer = [Diagnostics.Stopwatch]::StartNew()
            while ($Timer.ElapsedMilliseconds -lt 430) {
                $null = $Samples.Add((Icon-Hash $Slots[0]))
                Start-Sleep -Milliseconds 13
            }
            $LeftChanged = (Icon-Hash $Slots[0]) -ne $LeftBefore
            $RightChanged = (Icon-Hash $Slots[2]) -ne $RightBefore
            if ($LeftChanged -and $RightChanged) { break }
        }
        if (($Animations -ne 0 -and $Samples.Count -lt 3) -or !$LeftChanged -or !$RightChanged) {
            throw "Unexpected dock hover frames. Windows animations $Animations, frames $($Samples.Count), left changed $LeftChanged, right changed $RightChanged."
        }
        $StableSince = [Diagnostics.Stopwatch]::StartNew()
        $LeftSettled = Icon-Hash $Slots[0]
        Wait-Until 'dock hover frame stays stable' {
            $Current = Icon-Hash $Slots[0]
            if ($Current -ne $LeftSettled) {
                $script:LeftSettled = $Current
                $StableSince.Restart()
            }
            $StableSince.ElapsedMilliseconds -ge 220
        }
        $SelectedSettled = Icon-Hash $Slots[1]
        $RightSettled = Icon-Hash $Slots[2]
        $Spread = @(App-Slots $BarUi)
        if ($Spread[0].Left -ge $Slots[0].Left -or $Spread[2].Left -le $Slots[2].Left -or $Spread[1].Left -ne $Slots[1].Left) {
            throw 'The neighboring buttons did not move outward from a stationary selected button.'
        }
        foreach ($Offset in @(4, ([int]$Slots[1].Width - 4))) {
            Hover-App $Bar ([int]$Slots[1].Left + $Offset) ([int]($Slots[1].Top + $Slots[1].Height / 2))
            Start-Sleep -Milliseconds 220
            if ((Icon-Hash $Slots[0]) -ne $LeftSettled -or (Icon-Hash $Slots[1]) -ne $SelectedSettled -or (Icon-Hash $Slots[2]) -ne $RightSettled) {
                throw 'Moving within the selected icon changed the dock magnification.'
            }
        }
        Pass 'Dock magnification stays anchored while the pointer moves within the selected app'
        $null = [LightbarTest]::SetCursorPos($Primary.Left + 200, $Primary.Top + 150)
        $null = [LightbarTest]::PostMessage($Bar, 0x02A3, $Zero, $Zero)
        Wait-Until 'neighbor icons return to their normal size and position' {
            $Restored = @(App-Slots $BarUi)
            $Restored[0].Left -eq $Slots[0].Left -and $Restored[2].Left -eq $Slots[2].Left -and
                (Icon-Hash $Slots[0]) -eq $LeftBefore -and (Icon-Hash $Slots[2]) -eq $RightBefore
        }
        Pass 'Dock neighbors spread outward and return to their original positions'
        if ($Animations -ne 0) {
            Pass "Dock hover animates adjacent icons on both sides ($($Samples.Count) distinct samples) and returns them to normal"
        } else {
            Pass 'Dock hover magnifies adjacent icons on both sides with Windows animations off'
        }
    }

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
    Wait-Until 'edge reveal animation completes' { (Bounds $Bar).Bottom -eq $Primary.Bottom }
    Wait-Until 'rounded floating region' { (Region $Bar).Left -gt 0 }
    Hover-App $Bar ($Primary.Left + 200) ($Primary.Bottom - 20)
    Start-Sleep -Milliseconds 60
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
    $Preferences.SwitcherOpacity = 35
    Write-Preferences $Preferences
    $PointerMonitor = $AllScreens | Where-Object { !$_.Primary } | Select-Object -First 1
    if (!$PointerMonitor) { $PointerMonitor = [Windows.Forms.Screen]::PrimaryScreen }
    $ScreenBounds = $PointerMonitor.Bounds
    $CursorX = $ScreenBounds.Left + [int]($ScreenBounds.Width * 0.67)
    $CursorY = $ScreenBounds.Top + [int]($ScreenBounds.Height * 0.37)
    $PointerBar = if ($PointerMonitor.Primary) { $Bar } else { $Secondary }
    Wait-Until 'Alt+Tab monitor work area is settled' {
        $NativeWork = [LightbarTest]::WorkArea($CursorX, $CursorY)
        $PointerBar -eq $Zero -or $NativeWork.Bottom -eq (Bounds $PointerBar).Top
    }
    $null = [LightbarTest]::SetCursorPos($CursorX, $CursorY)
    $null = [LightbarTest]::Activate($One.Handle)
    Wait-Until 'first fixture foreground' { [LightbarTest]::GetForegroundWindow() -eq $One.Handle }
    Key 0x12
    Stroke 0x09
    Wait-Until 'Alt+Tab overlay' { [LightbarTest]::IsWindowVisible([LightbarTest]::FindByClass('LightbarWindowSwitcher')) }
    $Overlay = [LightbarTest]::FindByClass('LightbarWindowSwitcher')
    Pass 'Keyboard shortcut opens the custom switcher'
    $Rect = Bounds $Overlay
    $Width = $Rect.Right - $Rect.Left
    $Height = $Rect.Bottom - $Rect.Top
    $Work = [LightbarTest]::WorkArea($CursorX, $CursorY)
    $ExpectedX = $Work.Left + ([Math]::Max(0, $Work.Right - $Work.Left - $Width) -shr 1)
    $ExpectedY = $Work.Top + ([Math]::Max(0, $Work.Bottom - $Work.Top - $Height) -shr 1)
    if ($Rect.Left -ne $ExpectedX -or [Math]::Abs($Rect.Top - $ExpectedY) -gt 3) {
        throw "Alt+Tab was not centered on the pointer's display. Wanted $ExpectedX,$ExpectedY and found $($Rect.Left),$($Rect.Top)."
    }
    Pass 'Alt+Tab is centered on the monitor under the pointer'
    $Backdrop = [LightbarTest]::FindByClass('LightbarSwitcherBackdrop')
    [uint32]$KeyColor = 0
    [byte]$Alpha = 0
    [uint32]$Flags = 0
    if (![LightbarTest]::IsWindowVisible($Backdrop) -or
        ![LightbarTest]::GetLayeredWindowAttributes($Backdrop, [ref]$KeyColor, [ref]$Alpha, [ref]$Flags) -or $Alpha -ne 89) {
        throw 'Alt+Tab background opacity was not applied.'
    }
    Wait-Until 'live thumbnail first frame' { (Sample-Color (Bounds $Overlay) $SecondColor) -gt 8 }
    Pass 'Partially transparent switcher background preserves the source thumbnail colors'
    $NewColor = [Drawing.Color]::FromArgb(231, 122, 34)
    $Two.BackColor = $NewColor
    $Two.Refresh()
    Wait-Until 'DWM thumbnail updates live' { (Sample-Color (Bounds $Overlay) $NewColor) -gt 8 }
    Pass 'Live DWM thumbnail changes while the switcher is open'
    $Rect = Bounds $Overlay
    $Card = Sample-Color $Rect $NewColor -Position
    $SwitcherDpi = [LightbarTest]::GetDpiForWindow($Overlay)
    $Gap = [Math]::Round(12 * $SwitcherDpi / 96)
    $PitchX = [Math]::Round(300 * $SwitcherDpi / 96) + 2 * $Gap
    $PitchY = [Math]::Round(180 * $SwitcherDpi / 96) + [Math]::Round(40 * $SwitcherDpi / 96) + $Gap
    $Header = [Math]::Round(44 * $SwitcherDpi / 96)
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

    $Preferences.SwitcherOpacity = 0
    Write-Preferences $Preferences
    Start-Sleep -Milliseconds 150
    Key 0x12
    Stroke 0x09
    Wait-Until 'overlay opens with a transparent background' { [LightbarTest]::IsWindowVisible($Overlay) }
    Wait-Until 'visible thumbnail at zero background opacity' { (Sample-Color (Bounds $Overlay) $NewColor) -gt 8 }
    if (![LightbarTest]::GetLayeredWindowAttributes($Backdrop, [ref]$KeyColor, [ref]$Alpha, [ref]$Flags) -or $Alpha -ne 0) {
        throw 'The switcher background is not fully transparent.'
    }
    $Rect = Bounds $Overlay
    $Card = Sample-Color $Rect $NewColor -Position
    $Column = [int][Math]::Floor(($Card.X - $Gap) / $PitchX)
    $Row = [int][Math]::Floor(($Card.Y - $Gap - $Header) / $PitchY)
    $CloseX = ($Column + 1) * $PitchX - [Math]::Round(19 * $SwitcherDpi / 96)
    $CloseY = $Header + ($Row + 1) * $PitchY - [Math]::Round(19 * $SwitcherDpi / 96)
    $Click = [IntPtr](([int]$CloseY -shl 16) -bor [int]$CloseX)
    $null = [LightbarTest]::PostMessage($Overlay, 0x0202, $Zero, $Click)
    Wait-Until 'card close closes its own window' { $Two.IsDisposed }
    Wait-Until 'closed window removed from the open switcher' {
        [LightbarTest]::IsWindowVisible($Overlay) -and (Sample-Color (Bounds $Overlay) $NewColor) -eq 0
    }
    Stroke 0x1B
    Key 0x12 $true
    Wait-Until 'both switcher layers hide' { ![LightbarTest]::IsWindowVisible($Overlay) -and ![LightbarTest]::IsWindowVisible($Backdrop) }
    Pass 'Close button dismisses its window and updates the open switcher at zero background opacity'
    $Two = Fixture 'Lightbar test window two' $SecondColor ($Primary.Left + 535) ($Primary.Top + 155)
    $null = [LightbarTest]::Activate($One.Handle)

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
    $Bar = [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    $Docked = Bounds $Bar
    $MenuX = [int](($Docked.Right - $Docked.Left) * 0.70)
    $MenuY = ($Docked.Bottom - $Docked.Top) -shr 1
    $null = [LightbarTest]::SetCursorPos($Docked.Left + $MenuX, $Docked.Top + $MenuY)
    Key 0x10 $true
    $null = [LightbarTest]::PostMessage($Bar, 0x0205, $Zero, [IntPtr](($MenuY -shl 16) -bor $MenuX))
    [uint32]$BarOwner = 0
    $null = [LightbarTest]::GetWindowThreadProcessId($Bar,[ref]$BarOwner)
    Wait-Until 'normal taskbar context menu opens' {
        $Menu = [LightbarTest]::FindByClass('#32768')
        [uint32]$MenuOwner = 0
        $null = [LightbarTest]::GetWindowThreadProcessId($Menu,[ref]$MenuOwner)
        $MenuOwner -eq $BarOwner -and [LightbarTest]::IsWindowVisible($Menu)
    }
    $Quit = [LightbarTest]::FindQuit([LightbarTest]::FindByClass('#32768'))
    Click-At ([int](($Quit.Left + $Quit.Right) / 2)) ([int](($Quit.Top + $Quit.Bottom) / 2))
    Wait-Until 'taskbar menu Quit stops Lightbar' { [LightbarTest]::FindWindow('Shell_TrayWnd', 'Rust Taskbar') -eq $Zero }
    Pass 'Quit Lightbar is available in the normal taskbar menu and stops Lightbar'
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

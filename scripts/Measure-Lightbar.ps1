param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Label,
    [int]$Seconds = 45,
    [switch]$Steady,
    [string]$PinData
)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class LightbarBench {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
}
"@
function Stop-Bar {
    $Window = [LightbarBench]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    if ($Window -eq [IntPtr]::Zero) { return }
    [uint32]$BarId = 0
    [void][LightbarBench]::GetWindowThreadProcessId($Window, [ref]$BarId)
    [void][LightbarBench]::PostMessage($Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    $Existing = Get-Process -Id $BarId -ErrorAction SilentlyContinue
    if ($Existing -and !$Existing.WaitForExit(9000)) { throw "Lightbar did not exit cleanly." }
}
$Previous = @(Get-CimInstance Win32_Process -Filter "Name='lightbar.exe'" | Where-Object { $_.CommandLine -notmatch ' --watchdog ' })
$SavedProfile = $env:APPDATA
$SavedMarker = $env:LIGHTBAR_OUTSIDE_PACKAGE
$Profile = Join-Path $env:TEMP ('Lightbar-bench-' + [guid]::NewGuid().ToString())
$TaskDir = Join-Path $Profile 'Lightbar'
$ResultDir = Join-Path (Get-Location) 'dist'
New-Item $TaskDir,$ResultDir -ItemType Directory -Force | Out-Null
if ($Steady) { Set-Content (Join-Path $TaskDir 'settings.txt') 'glow=off' -Encoding ascii }
if ($PinData) {
    Copy-Item -LiteralPath (Join-Path $PinData 'taskbar.txt') -Destination $TaskDir
    $SavedShortcuts = Join-Path $PinData 'windows-pins'
    if (Test-Path -LiteralPath $SavedShortcuts) {
        Copy-Item -LiteralPath $SavedShortcuts -Destination $TaskDir -Recurse
    }
}
try {
    Stop-Bar
    $env:APPDATA = $Profile
    $env:LIGHTBAR_OUTSIDE_PACKAGE = '1'
    $Bar = Start-Process $Executable -PassThru
    Start-Sleep -Seconds 8
    $Bar.Refresh()
    if ($Bar.HasExited) { throw "Benchmark process exited with $($Bar.ExitCode)." }
    $Window = [LightbarBench]::FindWindow('Shell_TrayWnd', 'Rust Taskbar')
    if (![LightbarBench]::IsWindowVisible($Window)) { throw "No visible taskbar during benchmark." }
    $Watchdog = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($Bar.Id)" | Where-Object { $_.Name -eq 'lightbar.exe' } | Select-Object -First 1
    $Watch = if ($Watchdog) { Get-Process -Id $Watchdog.ProcessId }
    $Dwm = Get-Process dwm | Where-Object SessionId -eq $Bar.SessionId | Select-Object -First 1
    $StartCpu = $Bar.TotalProcessorTime.TotalMilliseconds
    $StartWatchCpu = if ($Watch) { $Watch.TotalProcessorTime.TotalMilliseconds } else { 0 }
    $Clock = [Diagnostics.Stopwatch]::StartNew()
    $Samples = while ($Clock.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 1000
        $Bar.Refresh()
        if ($Watch) { $Watch.Refresh() }
        $GpuSet = (Get-Counter '\GPU Engine(*)\Utilization Percentage' -ErrorAction Stop).CounterSamples
        $BarGpu = ($GpuSet | Where-Object InstanceName -like "pid_$($Bar.Id)_*" | Measure-Object CookedValue -Sum).Sum
        $DwmGpu = ($GpuSet | Where-Object InstanceName -like "pid_$($Dwm.Id)_*" | Measure-Object CookedValue -Sum).Sum
        $PrivateSet = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($Bar.Id)"
        [pscustomobject]@{
            PrivateWorkingSetMiB = $PrivateSet.WorkingSetPrivate / 1MB
            PrivateMiB = $Bar.PrivateMemorySize64 / 1MB
            WorkingSetMiB = $Bar.WorkingSet64 / 1MB
            WatchdogPrivateMiB = if ($Watch) { $Watch.PrivateMemorySize64 / 1MB } else { 0 }
            BarGpuPercent = [double]$BarGpu
            DwmGpuPercent = [double]$DwmGpu
        }
    }
    function Average($Key) { [Math]::Round(($Samples | Measure-Object $Key -Average).Average, 4) }
    $Elapsed = $Clock.Elapsed.TotalSeconds
    [pscustomobject]@{
        Label = $Label
        Seconds = [Math]::Round($Elapsed, 2)
        Samples = $Samples.Count
        TaskbarPrivateWorkingSetMiB = Average 'PrivateWorkingSetMiB'
        TaskbarPrivateMiB = Average 'PrivateMiB'
        TaskbarWorkingSetMiB = Average 'WorkingSetMiB'
        WatchdogPrivateMiB = Average 'WatchdogPrivateMiB'
        TaskbarCpuMsPerSec = [Math]::Round(($Bar.TotalProcessorTime.TotalMilliseconds - $StartCpu) / $Elapsed, 4)
        WatchdogCpuMsPerSec = if ($Watch) { [Math]::Round(($Watch.TotalProcessorTime.TotalMilliseconds - $StartWatchCpu) / $Elapsed, 4) } else { 0 }
        TaskbarGpuEnginePercentSum = Average 'BarGpuPercent'
        SessionDwmGpuEnginePercentSum = Average 'DwmGpuPercent'
    } | ConvertTo-Json | Tee-Object -FilePath (Join-Path $ResultDir "$Label.json")
} finally {
    Stop-Bar
    $env:APPDATA = $SavedProfile
    $env:LIGHTBAR_OUTSIDE_PACKAGE = $SavedMarker
    foreach ($Process in $Previous) {
        if ($Process.ExecutablePath -and (Test-Path -LiteralPath $Process.ExecutablePath)) {
            Start-Process -FilePath $Process.ExecutablePath
        }
    }
}

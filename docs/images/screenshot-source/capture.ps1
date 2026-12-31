[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$BinaryPath,
    # Files to open, in tab order.
    [Parameter(Mandatory = $true)][string[]]$Files,
    [Parameter(Mandatory = $true)][string]$OutputPng,
    # The size of the visible window frame, which is the size of the PNG.
    [int]$Width = 1400,
    [int]$Height = 792,
    [ValidateSet('light', 'dark', 'system', 'dim', 'dusk')][string]$Theme = 'dark',
    # Open the settings panel first, and turn the wheel down over it.
    [switch]$Settings,
    [ValidateRange(0, 50)][int]$PanelNotches = 0,
    # Before the capture, open the files once, scroll to this row and close.
    [ValidateRange(0, 1000000)][int]$LeaveAtRow = 0,
    # For the Store captures: the zoom level, how many data columns fill the
    # window, the data column to sort by (1 is the first), a text to find and
    # a row to scroll to.
    [ValidateRange(50, 300)][int]$ZoomPercent = 100,
    [ValidateRange(0, 20)][int]$FitColumns = 0,
    [ValidateRange(0, 20)][int]$SortColumn = 0,
    [string]$Find = '',
    [int]$ShowRow = -1,
    [ValidateRange(10, 1800)][int]$TimeoutSeconds = 900
)

# Starts LeanRows on Windows with the given files, sizes its window, waits
# until the status bar reads "Ready | ... | 100%" (the file is fully indexed),
# then saves the window as a PNG with PrintWindow and writes a JSON file next
# to it with the status text, the time to a full index and the process's peak
# working set at that moment. The theme is saved where the settings panel
# saves it (HKCU\Software\LeanRows, Theme) and the earlier value is put back.

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class LeanRowsCapture
{
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")] private static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    // WM_COMMAND with the settings button's command, then the wheel.
    public static void ShowSettings(IntPtr window, int command, int notches)
    {
        SendMessageW(window, 0x0111, (IntPtr)command, IntPtr.Zero);
        IntPtr panel = FindWindowExW(window, IntPtr.Zero, "LeanRows.SettingsPanel", null);
        if (panel == IntPtr.Zero) throw new InvalidOperationException("No settings panel.");
        for (int i = 0; i < notches; i++) SendMessageW(panel, 0x020A, (IntPtr)(-120 << 16), IntPtr.Zero);
    }

    // LVM_ENSUREVISIBLE on the rows, which carries no pointer.
    public static void ShowRow(IntPtr window, int row)
    {
        IntPtr list = FindWindowExW(window, IntPtr.Zero, "SysListView32", null);
        if (list == IntPtr.Zero) throw new InvalidOperationException("No rows.");
        SendMessageW(list, 0x1013, (IntPtr)row, IntPtr.Zero);
    }

    private delegate bool EnumProc(IntPtr window, IntPtr parameter);

    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc callback, IntPtr parameter);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr parameter);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassNameW(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowTextW(IntPtr window, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr hdc, uint flags);
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out RECT rect, int size);

    public static IntPtr MainWindow(int processId)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, parameter) =>
        {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != (uint)processId || !IsWindowVisible(window)) return true;
            var name = new StringBuilder(64);
            GetClassNameW(window, name, name.Capacity);
            if (name.ToString() == "LeanRows.NativeWindow") { found = window; return false; }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, string lparam);
    [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] private static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);

    public static void Command(IntPtr window, int command)
    {
        SendMessageW(window, 0x0111, (IntPtr)command, IntPtr.Zero);
    }

    public static void SetFind(IntPtr window, string text)
    {
        IntPtr edit = FindWindowExW(window, IntPtr.Zero, "Edit", null);
        if (edit == IntPtr.Zero) throw new InvalidOperationException("No search box.");
        SendMessageW(edit, 0x000C, IntPtr.Zero, text);
    }

    private static IntPtr List(IntPtr window)
    {
        IntPtr list = FindWindowExW(window, IntPtr.Zero, "SysListView32", null);
        if (list == IntPtr.Zero) throw new InvalidOperationException("No row list.");
        return list;
    }

    // Makes the first data columns share the width beside the row numbers, as
    // dragging the lines between the headers does.
    public static void FitColumns(IntPtr window, int columns)
    {
        IntPtr list = List(window);
        RECT rect;
        GetWindowRect(list, out rect);
        int numbers = (int)SendMessageW(list, 0x101D, IntPtr.Zero, null);
        int width = (rect.Right - rect.Left - numbers - 30) / columns;
        for (int column = 1; column <= columns; column++)
            SendMessageW(list, 0x101E, (IntPtr)column, (IntPtr)width);
    }

    public static void ClickHeader(IntPtr window, int column)
    {
        IntPtr list = List(window);
        RECT rect;
        GetWindowRect(FindWindowExW(list, IntPtr.Zero, "SysHeader32", null), out rect);
        int x = rect.Left + (int)SendMessageW(list, 0x101D, (IntPtr)column, null) / 2;
        for (int before = 0; before < column; before++)
            x += (int)SendMessageW(list, 0x101D, (IntPtr)before, null);
        SetCursorPos(x, (rect.Top + rect.Bottom) / 2);
        System.Threading.Thread.Sleep(300);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(300);
        SetCursorPos(5, 5);
    }

    public static string WindowText(IntPtr window)
    {
        var text = new StringBuilder(1024);
        GetWindowTextW(window, text, text.Capacity);
        return text.ToString();
    }

    public static string[] StaticTexts(IntPtr parent)
    {
        var texts = new List<string>();
        EnumChildWindows(parent, (window, parameter) =>
        {
            var name = new StringBuilder(64);
            GetClassNameW(window, name, name.Capacity);
            if (name.ToString() == "Static") texts.Add(WindowText(window));
            return true;
        }, IntPtr.Zero);
        return texts.ToArray();
    }

    // The visible frame, without the invisible resize border Windows adds.
    public static RECT FrameBounds(IntPtr window)
    {
        RECT rect;
        if (DwmGetWindowAttribute(window, 9, out rect, Marshal.SizeOf(typeof(RECT))) != 0)
            GetWindowRect(window, out rect);
        return rect;
    }
}
'@

function Set-SavedTheme {
    param([AllowNull()][string]$Value)
    if ($null -eq $Value) {
        Remove-ItemProperty -LiteralPath 'HKCU:\Software\LeanRows' -Name 'Theme' -ErrorAction SilentlyContinue
        return
    }
    $null = New-Item -Path 'HKCU:\Software\LeanRows' -Force -ErrorAction SilentlyContinue
    Set-ItemProperty -LiteralPath 'HKCU:\Software\LeanRows' -Name 'Theme' -Value $Value -Type String
}

$binary = (Resolve-Path -LiteralPath $BinaryPath).Path
$paths = @($Files | ForEach-Object { (Resolve-Path -LiteralPath $_).Path })
$output = [System.IO.Path]::GetFullPath($OutputPng)
$null = New-Item -ItemType Directory -Path ([System.IO.Path]::GetDirectoryName($output)) -Force

$savedKey = Get-Item -LiteralPath 'HKCU:\Software\LeanRows' -ErrorAction SilentlyContinue
$savedTheme = if ($null -ne $savedKey) { $savedKey.GetValue('Theme', $null) } else { $null }
Set-SavedTheme -Value $Theme
$savedZoom = if ($null -ne $savedKey) { $savedKey.GetValue('ZoomPercent', $null) } else { $null }
Set-ItemProperty -LiteralPath 'HKCU:\Software\LeanRows' -Name 'ZoomPercent' -Value $ZoomPercent -Type DWord
# Per-monitor awareness, so that a scaled screen gives real pixels.
$null = [LeanRowsCapture]::SetThreadDpiAwarenessContext([IntPtr](-4))

$arguments = ($paths | ForEach-Object { '"' + $_ + '"' }) -join ' '
if ($LeaveAtRow -gt 0) {
    $first = Start-Process -FilePath $binary -ArgumentList $arguments -PassThru
    Start-Sleep -Seconds 5
    $window = [LeanRowsCapture]::MainWindow($first.Id)
    [LeanRowsCapture]::ShowRow($window, $LeaveAtRow)
    Start-Sleep -Seconds 1
    $null = [LeanRowsCapture]::PostMessageW($window, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $first.WaitForExit(20000)) { throw 'The first launch did not close.' }
}
$process = Start-Process -FilePath $binary -ArgumentList $arguments -PassThru
try {
    $watch = [System.Diagnostics.Stopwatch]::StartNew()
    $window = [IntPtr]::Zero
    while ($window -eq [IntPtr]::Zero) {
        if ($watch.Elapsed.TotalSeconds -gt 60) { throw 'The LeanRows window did not appear.' }
        Start-Sleep -Milliseconds 100
        $window = [LeanRowsCapture]::MainWindow($process.Id)
    }

    # Size the window so that its visible frame is exactly Width x Height.
    $null = [LeanRowsCapture]::ShowWindow($window, 9)
    $null = [LeanRowsCapture]::SetWindowPos($window, [IntPtr]::Zero, 0, 0, $Width, $Height, 0x0014)
    Start-Sleep -Milliseconds 300
    $outer = New-Object LeanRowsCapture+RECT
    $null = [LeanRowsCapture]::GetWindowRect($window, [ref]$outer)
    $frame = [LeanRowsCapture]::FrameBounds($window)
    $extraWidth = ($outer.Right - $outer.Left) - ($frame.Right - $frame.Left)
    $extraHeight = ($outer.Bottom - $outer.Top) - ($frame.Bottom - $frame.Top)
    $null = [LeanRowsCapture]::SetWindowPos($window, [IntPtr]::Zero, 0, 0,
        $Width + $extraWidth, $Height + $extraHeight, 0x0014)
    $null = [LeanRowsCapture]::SetForegroundWindow($window)

    $status = ''
    $readyMs = $null
    while ($true) {
        if ($watch.Elapsed.TotalSeconds -gt $TimeoutSeconds) {
            throw "LeanRows did not finish indexing in $TimeoutSeconds s. Last status: $status"
        }
        # A detected separator or encoding comes first: "Separator: ... | Ready | ...".
        $status = @([LeanRowsCapture]::StaticTexts($window) |
            Where-Object { $_ -match '\| \d+ rows \|' }) | Select-Object -First 1
        if ($null -eq $status) { $status = '' }
        if ($status -match '(^|\| )Ready \|.*\| 100%$') {
            $readyMs = [long]$watch.ElapsedMilliseconds
            break
        }
        Start-Sleep -Milliseconds 100
    }
    $process.Refresh()
    $peakWorkingSet = [long]$process.PeakWorkingSet64
    $workingSet = [long]$process.WorkingSet64
    if ($Settings) {
        $source = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../../crates/leanrows-win32/src/native.rs') -Raw
        if ($source -notmatch 'const ID_VIEW_SETTINGS: u16 = (\d+);') { throw 'No settings command.' }
        [LeanRowsCapture]::ShowSettings($window, [int]$Matches[1], $PanelNotches)
    }
    if ($FitColumns -gt 0) { [LeanRowsCapture]::FitColumns($window, $FitColumns) }
    if ($SortColumn -gt 0) {
        [LeanRowsCapture]::ClickHeader($window, $SortColumn)
        Start-Sleep -Seconds 8
    }
    if ($Find) {
        [LeanRowsCapture]::SetFind($window, $Find)
        [LeanRowsCapture]::Command($window, 112)
        Start-Sleep -Seconds 4
    }
    if ($ShowRow -ge 0) { [LeanRowsCapture]::ShowRow($window, $ShowRow) }
    Start-Sleep -Milliseconds 1500
    Write-Host ('Status: ' + (([LeanRowsCapture]::StaticTexts($window) | Where-Object { $_ }) -join ' / '))

    $outer = New-Object LeanRowsCapture+RECT
    $null = [LeanRowsCapture]::GetWindowRect($window, [ref]$outer)
    $frame = [LeanRowsCapture]::FrameBounds($window)
    $fullWidth = $outer.Right - $outer.Left
    $fullHeight = $outer.Bottom - $outer.Top
    $bitmap = New-Object System.Drawing.Bitmap($fullWidth, $fullHeight, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    # PW_RENDERFULLCONTENT: ask DWM for the composed window, frame included.
    $printed = [LeanRowsCapture]::PrintWindow($window, $hdc, 2)
    $graphics.ReleaseHdc($hdc)
    $graphics.Dispose()
    if (-not $printed) { throw 'PrintWindow failed.' }
    $crop = New-Object System.Drawing.Rectangle(($frame.Left - $outer.Left), ($frame.Top - $outer.Top),
        ($frame.Right - $frame.Left), ($frame.Bottom - $frame.Top))
    $image = $bitmap.Clone($crop, $bitmap.PixelFormat)
    $bitmap.Dispose()
    $image.Save($output, [System.Drawing.Imaging.ImageFormat]::Png)
    $size = "$($image.Width)x$($image.Height)"
    if ($image.Width -ne $Width -or $image.Height -ne $Height) {
        throw "The capture is $size, not ${Width}x${Height}. Is the screen large enough?"
    }
    $image.Dispose()

    $record = [ordered]@{
        image = [System.IO.Path]::GetFileName($output)
        size = $size
        theme = $Theme
        window_title = [LeanRowsCapture]::WindowText($window)
        status = $status
        files = @($paths | ForEach-Object {
            [ordered]@{ name = [System.IO.Path]::GetFileName($_); bytes = (Get-Item -LiteralPath $_).Length }
        })
        executable_bytes = (Get-Item -LiteralPath $binary).Length
        executable_sha256 = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash
        fully_indexed_after_ms = $readyMs
        peak_working_set_bytes = $peakWorkingSet
        peak_working_set_mib = [math]::Round($peakWorkingSet / 1MB, 2)
        working_set_bytes = $workingSet
        windows = [System.Environment]::OSVersion.VersionString
        logical_processors = [System.Environment]::ProcessorCount
        png_sha256 = (Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash
    }
    $json = $record | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText([System.IO.Path]::ChangeExtension($output, '.json'), $json)
    $json
}
finally {
    if (-not $process.HasExited) {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        $null = $process.WaitForExit(10000)
    }
    Set-SavedTheme -Value $savedTheme
    if ($null -ne $savedZoom) {
        Set-ItemProperty -LiteralPath 'HKCU:\Software\LeanRows' -Name 'ZoomPercent' -Value $savedZoom -Type DWord
    } else {
        Remove-ItemProperty -LiteralPath 'HKCU:\Software\LeanRows' -Name 'ZoomPercent' -ErrorAction SilentlyContinue
    }
}

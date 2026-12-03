[CmdletBinding()]
param(
    [int]$Width = 1920,
    [int]$Height = 1080
)

# Sets the primary display's resolution. GitHub's Windows runners start at
# 1024x768, which is smaller than the 1400x792 capture; Windows will not size
# a window beyond the screen.

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class LeanRowsDisplay
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DEVMODE
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
        public int dmFields, dmPositionX, dmPositionY, dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels;
        public int dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
        public int dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2;
        public int dmPanningWidth, dmPanningHeight;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool EnumDisplaySettingsW(string device, int mode, ref DEVMODE devMode);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int ChangeDisplaySettingsW(ref DEVMODE devMode, int flags);
}
'@

Add-Type -AssemblyName System.Windows.Forms
"Screen before: $([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Size)"
$cmdlet = Get-Command Set-DisplayResolution -ErrorAction SilentlyContinue
if ($null -ne $cmdlet) {
    try {
        Set-DisplayResolution -Width $Width -Height $Height -Force
        "Screen after Set-DisplayResolution: $([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Size)"
        if ([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width -ge $Width) { return }
    }
    catch {
        "Set-DisplayResolution failed: $_"
    }
}

$mode = New-Object LeanRowsDisplay+DEVMODE
$mode.dmSize = [System.Runtime.InteropServices.Marshal]::SizeOf($mode)
if (-not [LeanRowsDisplay]::EnumDisplaySettingsW($null, -1, [ref]$mode)) {
    "EnumDisplaySettings(current) failed with $([System.Runtime.InteropServices.Marshal]::GetLastWin32Error()); trying mode 0."
    if (-not [LeanRowsDisplay]::EnumDisplaySettingsW($null, 0, [ref]$mode)) {
        throw 'EnumDisplaySettings failed.'
    }
}
"Before: $($mode.dmPelsWidth)x$($mode.dmPelsHeight)"
$mode.dmPelsWidth = $Width
$mode.dmPelsHeight = $Height
$mode.dmFields = 0x00080000 -bor 0x00100000
$result = [LeanRowsDisplay]::ChangeDisplaySettingsW([ref]$mode, 0)
if ($result -ne 0) {
    throw "ChangeDisplaySettings returned $result."
}
$null = [LeanRowsDisplay]::EnumDisplaySettingsW($null, -1, [ref]$mode)
"After: $($mode.dmPelsWidth)x$($mode.dmPelsHeight)"
"Screen after: $([System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Size)"

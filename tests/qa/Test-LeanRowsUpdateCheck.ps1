[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$BinaryPath,
    [ValidateRange(5, 120)][int]$TimeoutSeconds = 30
)

# The optional update check (docs/update-check.md) against a fake GitHub on
# 127.0.0.1, with the clock injected and every launch's values in a test
# store under HKCU\Software\LeanRows-tests. No launch contacts GitHub. It
# checks that winhttp.dll is delay-loaded; that with the check off no request
# arrives and winhttp.dll is never loaded; that with it on one request
# arrives after the first table, with only the fixed headers, the time saved
# first, and the notice shown and dismissed; that a launch the same day makes
# none and one a day later makes one; that a smoke test, a launch with test
# hooks but no test address, and a mistyped hook make none; and that the
# reader's own values under HKCU\Software\LeanRows are exactly as before.

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'

function Assert-True {
    param(
        [Parameter(Mandatory = $true)][bool]$Condition,
        [Parameter(Mandatory = $true)][string]$Message
    )
    if (-not $Condition) {
        throw $Message
    }
    Write-Host "PASS $Message"
}

if (-not ('LeanRowsUpdateTest.FakeGitHub' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace LeanRowsUpdateTest {
    // Answers every request with Body and records its request line and headers.
    public sealed class FakeGitHub : IDisposable {
        private readonly TcpListener listener = new TcpListener(IPAddress.Loopback, 0);
        private readonly List<string[]> requests = new List<string[]>();
        private readonly Thread thread;
        public volatile string Body = "{}";

        public FakeGitHub() {
            listener.Start();
            thread = new Thread(Serve) { IsBackground = true };
            thread.Start();
        }

        public int Port { get { return ((IPEndPoint)listener.LocalEndpoint).Port; } }

        public string[][] Requests { get { lock (requests) { return requests.ToArray(); } } }

        private void Serve() {
            while (true) {
                TcpClient client;
                try { client = listener.AcceptTcpClient(); } catch { return; }
                using (client) {
                    try {
                        client.ReceiveTimeout = 5000;
                        var stream = client.GetStream();
                        var reader = new StreamReader(stream, Encoding.ASCII);
                        var lines = new List<string>();
                        string line;
                        while ((line = reader.ReadLine()) != null && line.Length > 0) { lines.Add(line); }
                        lock (requests) { requests.Add(lines.ToArray()); }
                        var body = Encoding.UTF8.GetBytes(Body);
                        var head = Encoding.ASCII.GetBytes(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: " +
                            body.Length + "\r\nConnection: close\r\n\r\n");
                        stream.Write(head, 0, head.Length);
                        stream.Write(body, 0, body.Length);
                    } catch { }
                }
            }
        }

        public void Dispose() { listener.Stop(); }
    }

    public static class Window {
        private delegate bool EnumProc(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr parameter);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(IntPtr window, StringBuilder text, int count);
        [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")] private static extern IntPtr GetDlgItem(IntPtr window, int id);
        [DllImport("user32.dll")] private static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

        public static string[] VisibleTexts(IntPtr top) {
            var texts = new List<string>();
            EnumChildWindows(top, (child, parameter) => {
                if (IsWindowVisible(child)) {
                    var text = new StringBuilder(512);
                    GetWindowText(child, text, text.Capacity);
                    if (text.Length > 0) { texts.Add(text.ToString()); }
                }
                return true;
            }, IntPtr.Zero);
            return texts.ToArray();
        }

        public static bool ControlVisible(IntPtr top, int id) {
            var control = GetDlgItem(top, id);
            return control != IntPtr.Zero && IsWindowVisible(control);
        }

        // BM_CLICK on the control with this ID.
        public static bool Click(IntPtr top, int id) {
            var control = GetDlgItem(top, id);
            if (control == IntPtr.Zero) { return false; }
            SendMessage(control, 0x00F5, IntPtr.Zero, IntPtr.Zero);
            return true;
        }
    }
}
'@
}

# The IDs native.rs gives the notice's buttons.
$OpenReleaseId = 171
$DismissId = 172
$Start = 1764547200
$Day = 86400
$UserKey = 'HKCU:\Software\LeanRows'
$TestRoot = 'HKCU:\Software\LeanRows-tests'
$UpdateValueNames = @('UpdateCheck', 'UpdateCheckLast', 'UpdateDismissed')

$binary = (Resolve-Path -LiteralPath $BinaryPath).Path
$version = (& (Join-Path $PSScriptRoot '..\..\scripts\Get-WorkspaceVersion.ps1')).Trim()
$parts = $version.Split('.')
$newer = '{0}.{1}.0' -f $parts[0], ([int]$parts[1] + 1)
$release = '{"url":"https://evil.invalid/","html_url":"https://evil.invalid/x","tag_name":"v' + $newer +
    '","draft":false,"prerelease":false,"assets":[]}'

function Get-UserUpdateValues {
    $item = Get-ItemProperty -LiteralPath $UserKey -ErrorAction SilentlyContinue
    $values = [ordered]@{}
    foreach ($name in $UpdateValueNames) {
        $values[$name] = if ($null -ne $item -and $item.PSObject.Properties[$name]) { [string]$item.$name } else { '<absent>' }
    }
    $values | ConvertTo-Json -Compress
}

function Set-TestStore {
    param([Parameter(Mandatory = $true)][string]$Name, [hashtable]$Values = @{})
    $path = Join-Path $TestRoot $Name
    Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue
    $null = New-Item -Path $path -Force
    foreach ($entry in $Values.GetEnumerator()) {
        $type = if ($entry.Key -eq 'UpdateCheckLast') { 'QWord' } elseif ($entry.Key -eq 'UpdateDismissed') { 'String' } else { 'DWord' }
        Set-ItemProperty -LiteralPath $path -Name $entry.Key -Value $entry.Value -Type $type
    }
}

function Get-TestStore {
    param([Parameter(Mandatory = $true)][string]$Name)
    Get-ItemProperty -LiteralPath (Join-Path $TestRoot $Name) -ErrorAction SilentlyContinue
}

# The DLLs in leanrows.exe's import table and in its delay-load import table.
function Get-PeImports {
    param([Parameter(Mandatory = $true)][string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    $sections = [BitConverter]::ToUInt16($bytes, $pe + 6)
    $optionalSize = [BitConverter]::ToUInt16($bytes, $pe + 20)
    $optional = $pe + 24
    $table = $optional + $optionalSize
    $toOffset = {
        param([uint32]$Rva)
        for ($index = 0; $index -lt $sections; $index++) {
            $section = $table + 40 * $index
            $address = [BitConverter]::ToUInt32($bytes, $section + 12)
            $size = [Math]::Max([BitConverter]::ToUInt32($bytes, $section + 8), [BitConverter]::ToUInt32($bytes, $section + 16))
            if ($Rva -ge $address -and $Rva -lt $address + $size) {
                return [int]($Rva - $address + [BitConverter]::ToUInt32($bytes, $section + 20))
            }
        }
        throw "RVA $Rva is outside every section."
    }
    $readName = {
        param([uint32]$Rva)
        $start = & $toOffset $Rva
        $end = $start
        while ($bytes[$end] -ne 0) { $end++ }
        [System.Text.Encoding]::ASCII.GetString($bytes, $start, $end - $start).ToLowerInvariant()
    }
    $directory = { param([int]$Index) [BitConverter]::ToUInt32($bytes, $optional + 112 + 8 * $Index) }
    $imports = New-Object System.Collections.Generic.List[string]
    $rva = & $directory 1
    if ($rva -ne 0) {
        for ($entry = & $toOffset $rva; [BitConverter]::ToUInt32($bytes, $entry + 12) -ne 0; $entry += 20) {
            $imports.Add((& $readName ([BitConverter]::ToUInt32($bytes, $entry + 12))))
        }
    }
    $delayed = New-Object System.Collections.Generic.List[string]
    $rva = & $directory 13
    if ($rva -ne 0) {
        for ($entry = & $toOffset $rva; [BitConverter]::ToUInt32($bytes, $entry + 4) -ne 0; $entry += 32) {
            $delayed.Add((& $readName ([BitConverter]::ToUInt32($bytes, $entry + 4))))
        }
    }
    [pscustomobject]@{ imports = $imports.ToArray(); delayed = $delayed.ToArray() }
}

function Test-ModuleLoaded {
    param([Parameter(Mandatory = $true)][System.Diagnostics.Process]$Process, [string]$Name = 'winhttp.dll')
    $Process.Refresh()
    @($Process.Modules | Where-Object { $_.ModuleName -ieq $Name }).Count -gt 0
}

# Starts LeanRows on `$Document` with these hooks and waits for its window.
function Start-LeanRows {
    param([Parameter(Mandatory = $true)][string[]]$Hooks, [Parameter(Mandatory = $true)][string]$Document)
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $binary
    $info.WorkingDirectory = [System.IO.Path]::GetDirectoryName($binary)
    $info.Arguments = (($Hooks + @('--', ('"' + $Document + '"'))) -join ' ')
    $info.UseShellExecute = $false
    $process = [System.Diagnostics.Process]::Start($info)
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    do {
        Start-Sleep -Milliseconds 100
        $process.Refresh()
    } while ($process.MainWindowHandle -eq [IntPtr]::Zero -and -not $process.HasExited -and [DateTime]::UtcNow -lt $deadline)
    if ($process.MainWindowHandle -eq [IntPtr]::Zero) {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        throw 'The LeanRows window did not appear.'
    }
    $process
}

function Stop-LeanRows {
    param([Parameter(Mandatory = $true)][System.Diagnostics.Process]$Process)
    try {
        $null = $Process.CloseMainWindow()
        if (-not $Process.WaitForExit($TimeoutSeconds * 1000)) {
            Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue
            throw 'LeanRows did not exit after WM_CLOSE.'
        }
        Assert-True -Condition ($Process.ExitCode -eq 0) -Message "LeanRows exited with code 0 ($($Process.ExitCode))"
    }
    finally {
        $Process.Dispose()
    }
}

function Wait-Until {
    param([Parameter(Mandatory = $true)][scriptblock]$Condition, [int]$Seconds = $TimeoutSeconds)
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    $false
}

function Test-NoticeShown {
    param([Parameter(Mandatory = $true)][System.Diagnostics.Process]$Process)
    @([LeanRowsUpdateTest.Window]::VisibleTexts($Process.MainWindowHandle) | Where-Object { $_.Contains($newer) }).Count -gt 0
}

$userBefore = Get-UserUpdateValues
$imports = Get-PeImports -Path $binary
Assert-True -Condition ($imports.delayed -contains 'winhttp.dll' -and $imports.imports -notcontains 'winhttp.dll') `
    -Message ('winhttp.dll is delay-loaded, not imported at start-up (delay-loaded: ' + ($imports.delayed -join ', ') + ')')

$directory = Join-Path ([System.IO.Path]::GetTempPath()) ('leanrows-update-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $directory
$document = Join-Path $directory 'rows.csv'
[System.IO.File]::WriteAllText($document, "name,value`r`nalpha,1`r`nbeta,2`r`n", (New-Object System.Text.UTF8Encoding($false)))
$server = New-Object LeanRowsUpdateTest.FakeGitHub
$server.Body = $release
$url = "--update-check-url=http://127.0.0.1:$($server.Port)/latest"
$store = 'qa-' + [Guid]::NewGuid().ToString('N').Substring(0, 12)
$storeHook = "--update-check-store=$store"
try {
    # 1. Off: an empty store. No request, and winhttp.dll is never loaded.
    Set-TestStore -Name $store
    $app = Start-LeanRows -Hooks @($url, "--update-check-now=$Start", $storeHook) -Document $document
    Start-Sleep -Seconds 6
    Assert-True -Condition ($server.Requests.Count -eq 0) -Message 'with the check off no request arrives'
    Assert-True -Condition (-not (Test-ModuleLoaded -Process $app)) -Message 'with the check off winhttp.dll is not loaded'
    Stop-LeanRows -Process $app
    Assert-True -Condition ($null -eq (Get-TestStore -Name $store).PSObject.Properties['UpdateCheckLast']) `
        -Message 'with the check off no check time is saved'

    # 2. On: one request after the first table, with the fixed headers only,
    #    the time saved, and the notice with the release page button.
    Set-TestStore -Name $store -Values @{ UpdateCheck = 1 }
    $app = Start-LeanRows -Hooks @($url, "--update-check-now=$Start", $storeHook) -Document $document
    Assert-True -Condition (Wait-Until { $server.Requests.Count -ge 1 }) -Message 'with the check on one request arrives'
    Assert-True -Condition (Wait-Until { Test-NoticeShown -Process $app }) -Message "the notice names $newer"
    Assert-True -Condition ([LeanRowsUpdateTest.Window]::ControlVisible($app.MainWindowHandle, $OpenReleaseId)) `
        -Message 'a copy that no package manager installed shows the release page button'
    Assert-True -Condition (Test-ModuleLoaded -Process $app) -Message 'winhttp.dll is loaded once a check runs'
    $request = $server.Requests[0]
    Assert-True -Condition ($request[0] -eq 'GET /latest HTTP/1.1') -Message "the request line is GET /latest ($($request[0]))"
    $headers = @{}
    foreach ($line in $request[1..($request.Count - 1)]) {
        $name, $value = $line -split ':\s*', 2
        $headers[$name.ToLowerInvariant()] = $value
    }
    Assert-True -Condition ($headers['user-agent'] -eq 'LeanRows-update-check') -Message 'a fixed User-Agent'
    Assert-True -Condition ($headers['accept'] -eq 'application/vnd.github+json') -Message 'a fixed Accept header'
    $names = @($headers.Keys | Sort-Object)
    Assert-True -Condition (($names -join ',') -eq 'accept,connection,host,user-agent') `
        -Message ('only Host, User-Agent, Accept and Connection are sent (' + ($names -join ', ') + ')')
    Assert-True -Condition ([long](Get-TestStore -Name $store).UpdateCheckLast -eq $Start) -Message 'the check time is saved in the test store'
    Assert-True -Condition ([LeanRowsUpdateTest.Window]::Click($app.MainWindowHandle, $DismissId)) -Message 'the dismiss button exists'
    Assert-True -Condition (Wait-Until { -not (Test-NoticeShown -Process $app) } 10) -Message 'dismissing hides the notice'
    Assert-True -Condition ((Get-TestStore -Name $store).UpdateDismissed -eq $newer) -Message 'the dismissed version is saved'
    Stop-LeanRows -Process $app
    Assert-True -Condition ($server.Requests.Count -eq 1) -Message 'one launch makes one request'

    # 3. The same day: none.
    $app = Start-LeanRows -Hooks @($url, "--update-check-now=$($Start + 3600)", $storeHook) -Document $document
    Start-Sleep -Seconds 6
    Assert-True -Condition ($server.Requests.Count -eq 1) -Message 'a launch an hour later makes no request'
    Assert-True -Condition (-not (Test-ModuleLoaded -Process $app)) -Message 'and loads no winhttp.dll'
    Stop-LeanRows -Process $app

    # 4. A day later: one more, and the dismissed version stays hidden.
    $app = Start-LeanRows -Hooks @($url, "--update-check-now=$($Start + $Day)", $storeHook) -Document $document
    Assert-True -Condition (Wait-Until { $server.Requests.Count -ge 2 }) -Message 'a launch a day later makes one more request'
    Start-Sleep -Seconds 3
    Assert-True -Condition (-not (Test-NoticeShown -Process $app)) -Message 'a dismissed version is not shown again'
    Stop-LeanRows -Process $app

    # 5. Test hooks without a test address, a smoke test, and a mistyped
    #    hook: no request.
    Set-TestStore -Name $store -Values @{ UpdateCheck = 1 }
    $app = Start-LeanRows -Hooks @("--update-check-now=$($Start + 9 * $Day)", $storeHook) -Document $document
    Start-Sleep -Seconds 6
    Assert-True -Condition (-not (Test-ModuleLoaded -Process $app)) -Message 'test hooks without a test address make no request'
    Stop-LeanRows -Process $app
    foreach ($arguments in @(
            "--smoke-test $url --update-check-now=$($Start + 9 * $Day) $storeHook",
            '--update-check-url=https://api.github.com/repos/abooodbah/leanrows/releases/latest')) {
        $info = New-Object System.Diagnostics.ProcessStartInfo
        $info.FileName = $binary
        $info.Arguments = $arguments
        $info.UseShellExecute = $false
        $info.RedirectStandardError = $true
        $info.RedirectStandardOutput = $true
        $process = [System.Diagnostics.Process]::Start($info)
        $null = $process.StandardError.ReadToEndAsync()
        $null = $process.StandardOutput.ReadToEndAsync()
        Assert-True -Condition $process.WaitForExit($TimeoutSeconds * 1000) -Message "LeanRows exits ($arguments)"
        $expected = if ($arguments.StartsWith('--smoke-test')) { 0 } else { 2 }
        Assert-True -Condition ($process.ExitCode -eq $expected) -Message "exit code $expected ($($process.ExitCode)) for $arguments"
        $process.Dispose()
    }
    Assert-True -Condition ($server.Requests.Count -eq 2) -Message 'no other launch made a request'
}
finally {
    $server.Dispose()
    Remove-Item -LiteralPath (Join-Path $TestRoot $store) -Recurse -Force -ErrorAction SilentlyContinue
    if (@(Get-ChildItem -LiteralPath $TestRoot -ErrorAction SilentlyContinue).Count -eq 0) {
        Remove-Item -LiteralPath $TestRoot -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $directory -Recurse -Force -ErrorAction SilentlyContinue
}

Assert-True -Condition ((Get-UserUpdateValues) -eq $userBefore) `
    -Message "the reader's own update values are as before ($userBefore)"
Write-Host 'LeanRows update check: all checks passed.'

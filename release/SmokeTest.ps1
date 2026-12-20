# Optional manual release gate. Run on a Windows desktop with the x64 WebView2 Runtime.
# It starts only the specified portable vertune.exe and uses a synthetic temporary profile.
[CmdletBinding()]
param([string]$PortableFolder = $PSScriptRoot, [ValidateRange(10,180)][int]$TimeoutSeconds = 45)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'A real Windows desktop is required.' }
$exe = Join-Path (Resolve-Path -LiteralPath $PortableFolder).Path 'vertune.exe'
$dll = Join-Path (Split-Path -LiteralPath $exe) 'WebView2Loader.dll'
if (!(Test-Path -LiteralPath $dll -PathType Leaf)) { throw "Not found: $dll" }
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Not found: $exe" }
$probe = Join-Path ([IO.Path]::GetTempPath()) ('vertune-smoke-' + [Guid]::NewGuid().ToString('N'))
$profile = Join-Path $probe 'Luma'
$null = [IO.Directory]::CreateDirectory($profile)
$state = Join-Path $profile 'state.json'
$backup = Join-Path $profile 'previous.json'
$regularLog = Join-Path $profile 'startup.log'
$encoding = New-Object System.Text.UTF8Encoding($false)
Write-Host "Windows $([Environment]::OSVersion.Version); EXE $((Get-Item -LiteralPath $exe).VersionInfo.FileVersion)"
Write-Host "Isolated test data and logs: $probe"
function Launch-Probe([string]$Mode, [string]$Name) {
    $logRoot = switch ($Mode) {
        '--safe-mode' { Join-Path $profile 'SafeMode' }
        '--private' { Join-Path $profile 'Private' }
        default { $profile }
    }
    $log = Join-Path $logRoot 'startup.log'
    $psi = New-Object Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.WorkingDirectory = [IO.Path]::GetDirectoryName($exe)
    $psi.UseShellExecute = $false
    $psi.Arguments = $Mode
    $psi.EnvironmentVariables['LOCALAPPDATA'] = $probe
    # Delete the previous marker only in the synthetic temp profile.
    if ([IO.File]::Exists($log)) { [IO.File]::Delete($log) }
    $p = [Diagnostics.Process]::Start($psi)
    try {
        $started = $false
        $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
        while ((Get-Date) -lt $deadline) {
            $p.Refresh()
            if ($p.HasExited) { throw "$Name exited before startup; see $log" }
            $lines = @(Get-Content -LiteralPath $log -ErrorAction SilentlyContinue)
            if ($lines -contains 'UI initialized' -and $p.MainWindowHandle -ne [IntPtr]::Zero) {
                $started = $true; break
            }
            Start-Sleep -Milliseconds 250
        }
        if (!$started) { throw "$Name did not mount and open its window; see $log" }
        Write-Host "Observe the Vertune start page and window for $Name (3 seconds)."
        Start-Sleep -Seconds 3
        if (!$p.CloseMainWindow() -or !$p.WaitForExit(10000)) { throw "$Name did not close normally." }
        if ($p.ExitCode -ne 0) { throw "$Name exited with $($p.ExitCode)." }
        Copy-Item -LiteralPath $log -Destination (Join-Path $probe "$Name.log")
        Write-Host "PASS $Name : shell acknowledged, window opened and closed normally."
    } finally {
        if (!$p.HasExited) { $p.Kill(); $null = $p.WaitForExit(5000) }
        $p.Dispose()
    }
}
Launch-Probe '' 'cold-launch'
$marker = 'keep-' + [Guid]::NewGuid().ToString('N')
$fixture = @{version=1; next=3; active=1; tabs=@(@{id=1;url='';title='';group=''},@{id=2;url='';title='';group=''}); notes=$marker}
[IO.File]::WriteAllText($backup, ($fixture | ConvertTo-Json -Depth 6), $encoding)
[IO.File]::WriteAllText($state, '{"version":1,"tabs":null}', $encoding)
Launch-Probe '' 'profile-recovery'
$restored = Get-Content -Raw -Encoding UTF8 -LiteralPath $state | ConvertFrom-Json
$previous = Get-Content -Raw -Encoding UTF8 -LiteralPath $backup | ConvertFrom-Json
if ($restored.notes -ne $marker -or $restored.tabs.Count -ne 2 -or $previous.notes -ne $marker) {
    throw 'Recovery did not preserve both tabs, the marker, and a readable backup.'
}
$before = (Get-FileHash -LiteralPath $state -Algorithm SHA256).Hash
$logBefore = (Get-FileHash -LiteralPath $regularLog -Algorithm SHA256).Hash
Launch-Probe '--safe-mode' 'safe-mode'
if ((Get-FileHash -LiteralPath $state -Algorithm SHA256).Hash -ne $before) { throw 'Safe mode changed the regular profile.' }
Launch-Probe '--private' 'private-mode'
if ((Get-FileHash -LiteralPath $state -Algorithm SHA256).Hash -ne $before) { throw 'Private mode changed the regular profile.' }
if ((Get-FileHash -LiteralPath $regularLog -Algorithm SHA256).Hash -ne $logBefore) { throw 'Isolated mode changed the regular startup log.' }
Write-Host 'PASS: cold launch, profile recovery, and isolated mode checks. Visual rendering, website navigation, and downloads still need direct testing.'

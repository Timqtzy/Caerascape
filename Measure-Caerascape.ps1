# Read-only tray playback sampler. All memory columns use decimal MB.
[CmdletBinding()]
param(
    [ValidateRange(1,86400)][int]$Seconds = 120,
    [ValidateRange(1,300)][int]$Interval = 5
)
$ErrorActionPreference = 'Stop'
$players = @(Get-Process -Name caerascape)
if ($players.Count -ne 1) { throw 'Expected one running Caerascape instance.' }
$player = $players[0]
$cores = [Environment]::ProcessorCount
$startCpu = $player.CPU
$timer = [Diagnostics.Stopwatch]::StartNew()
while ($timer.Elapsed.TotalSeconds -lt $Seconds) {
    Start-Sleep -Milliseconds ([Math]::Max(1, [Math]::Min(1000 * $Interval, 1000 * $Seconds - $timer.ElapsedMilliseconds)))
    $player.Refresh()
    if ($player.HasExited) { throw 'Caerascape exited during measurement.' }
    $elapsed = $timer.Elapsed.TotalSeconds
    $cpu = $player.CPU
    $private = Get-CimInstance -ClassName Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($player.Id)" -ErrorAction SilentlyContinue
    [pscustomobject]@{
        Seconds = [Math]::Round($elapsed,1)
        ProcessId = $player.Id
        AverageCpuPercent = [Math]::Round(100 * ($cpu - $startCpu) / ($cores * $elapsed), 2)
        ResidentMB = [Math]::Round($player.WorkingSet64 / 1e6, 2)
        PrivateResidentMB = if ($private) { [Math]::Round($private.WorkingSetPrivate / 1e6, 2) }
        PrivateCommitMB = [Math]::Round($player.PrivateMemorySize64 / 1e6, 2)
        Handles = $player.HandleCount
    }
}

# Read-only tray playback sampler. All memory columns use decimal MB.
[CmdletBinding()]
param(
    [ValidateRange(1,86400)][int]$Seconds = 120,
    [ValidateRange(1,300)][int]$Interval = 5,
    [switch]$Breakdown
)
$ErrorActionPreference = 'Stop'
$players = @(Get-Process -Name caerascape)
if ($players.Count -gt 1) {
    $managerIds = @(Get-CimInstance Win32_Process -Filter "Name='caerascape.exe'" |
        Where-Object { $_.CommandLine -match '(?:^|\s)"?--manager"?(?:\s|$)' } |
        Select-Object -ExpandProperty ProcessId)
    $players = @($players | Where-Object { $_.Id -notin $managerIds })
}
if ($players.Count -ne 1) { throw 'Expected one running Caerascape instance.' }
$player = $players[0]
$cores = [Environment]::ProcessorCount
# Compile before timing. QueryWorkingSet reads page metadata only and avoids
# starting a WMI performance query on every sample.
if ([Environment]::Is64BitProcess) {
    if (-not ('CaerascapeResident' -as [type])) {
        Add-Type @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class CaerascapeResident {
    [DllImport("psapi.dll", SetLastError = true)]
    static extern bool QueryWorkingSet(IntPtr process, [Out] ulong[] pages, int size);

    static ulong[] Snapshot(Process process) {
        int size = (int)(process.WorkingSet64 / 4096) + 4096;
        ulong[] pages;
        for (;;) {
            pages = new ulong[size];
            if (QueryWorkingSet(process.Handle, pages, checked(size * 8))) break;
            int error = Marshal.GetLastWin32Error();
            if (error != 24 || size > 4194304) throw new Win32Exception(error);
            size *= 2;
        }
        return pages;
    }
    public static long PrivateBytes(Process process) {
        var pages = Snapshot(process);
        long bytes = 0;
        // PSAPI_WORKING_SET_BLOCK.Shared is bit 8 of each page entry.
        for (int i = 1; i <= (int)pages[0]; i++)
            if ((pages[i] & 256UL) == 0) bytes += 4096;
        return bytes;
    }
    public static Dictionary<string,long> Count(Process process) {
        var pages = Snapshot(process);
        int n = checked((int)pages[0]);
        Array.Sort(pages, 1, n);
        var modules = new SortedDictionary<ulong,ProcessModule>();
        foreach (ProcessModule m in process.Modules) modules[(ulong)m.BaseAddress] = m;
        var totals = new Dictionary<string,long>(StringComparer.OrdinalIgnoreCase);
        long remaining = 4096L * n;
        int i = 1;
        foreach (var item in modules) {
            ulong end = item.Key + (ulong)item.Value.ModuleMemorySize;
            while (i <= n && pages[i] < item.Key) i++;
            int start = i;
            while (i <= n && pages[i] < end) i++;
            if (i == start) continue;
            long bytes = 4096L * (i - start);
            long previous;
            totals.TryGetValue(item.Value.ModuleName, out previous);
            totals[item.Value.ModuleName] = previous + bytes;
            remaining -= bytes;
        }
        totals["Outside loaded modules (heaps, stacks, mappings, etc.)"] = remaining;
        return totals;
    }
}
'@
    }
} elseif ($Breakdown) {
    throw 'Use 64-bit PowerShell for -Breakdown.'
}
$player.Refresh()
$startCpu = $player.CPU
$timer = [Diagnostics.Stopwatch]::StartNew()
$samples = 0
$total = 0.0
$peak = 0
while ($timer.Elapsed.TotalSeconds -lt $Seconds) {
    Start-Sleep -Milliseconds ([Math]::Max(1, [Math]::Min(1000 * $Interval, 1000 * $Seconds - $timer.ElapsedMilliseconds)))
    $player.Refresh()
    if ($player.HasExited) { throw 'Caerascape exited during measurement.' }
    $elapsed = $timer.Elapsed.TotalSeconds
    $cpu = $player.CPU
    $private = if ([Environment]::Is64BitProcess) {
        [CaerascapeResident]::PrivateBytes($player)
    } else {
        (Get-CimInstance -ClassName Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($player.Id)" -ErrorAction SilentlyContinue).WorkingSetPrivate
    }
    $samples++
    $total += $player.WorkingSet64
    $peak = [Math]::Max([long]$peak, $player.WorkingSet64)
    [pscustomobject]@{
        Seconds = [Math]::Round($elapsed,1)
        ProcessId = $player.Id
        AverageCpuPercent = [Math]::Round(100 * ($cpu - $startCpu) / ($cores * $elapsed), 2)
        ResidentMB = [Math]::Round($player.WorkingSet64 / 1e6, 2)
        AverageResidentMB = [Math]::Round($total / $samples / 1e6, 2)
        SampledPeakMB = [Math]::Round($peak / 1e6, 2)
        PrivateResidentMB = if ($private) { [Math]::Round($private / 1e6, 2) }
        PrivateCommitMB = [Math]::Round($player.PrivateMemorySize64 / 1e6, 2)
        Handles = $player.HandleCount
    }
}

if ($Breakdown) {
    $player.Refresh()
    $groups = [CaerascapeResident]::Count($player)
    Write-Host 'Resident MB by address range at the end of sampling (includes shared pages)'
    $groups.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 12 |
        ForEach-Object { Write-Host ('{0,8:N2}  {1}' -f ($_.Value / 1e6), $_.Key) }
}

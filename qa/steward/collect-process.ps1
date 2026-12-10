# Attach-only synthetic lab collector. Windows PowerShell 5.1+; NOT TESTED on Windows yet.
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][ValidateRange(1,2147483647)][int]$ProcessId,
    [Parameter(Mandatory=$true)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$BuildCommit,
    [Parameter(Mandatory=$true)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ArtifactSha256,
    [Parameter(Mandatory=$true)][ValidateSet('physical','vm','hosted')][string]$HostClass,
    [Parameter(Mandatory=$true)][ValidateSet('idle','interaction','soak','smoke')][string]$Scenario,
    [Parameter(Mandatory=$true)][string]$OutDir,
    [ValidateRange(5,28800)][int]$DurationSeconds = 60,
    [ValidateRange(250,10000)][int]$IntervalMs = 1000
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows required' }
$p = Get-Process -Id $ProcessId
try {
    $started = $p.StartTime.ToUniversalTime()
    $hash = (Get-FileHash -LiteralPath $p.MainModule.FileName -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $ArtifactSha256.ToLowerInvariant()) { throw 'Artifact hash mismatch' }
    if ($p.HasExited) { throw 'Target exited before measurement' }
    if (Test-Path -LiteralPath $OutDir) { throw 'Choose a new output directory' }
    $destination = (New-Item -ItemType Directory -Path $OutDir -ErrorAction Stop).FullName
    $rows = [System.Collections.Generic.List[object]]::new()
    $cpuCount = [Environment]::ProcessorCount
    $startUtc = [DateTime]::UtcNow.ToString('o')
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $status = 'partial'
    $failure = $null
    try {
        do {
            $p.Refresh()
            if ($p.HasExited -or $p.StartTime.ToUniversalTime() -ne $started) { throw 'Target identity lost' }
            $rows.Add([pscustomobject][ordered]@{
                elapsed_seconds = $clock.Elapsed.TotalSeconds
                utc = [DateTime]::UtcNow.ToString('o')
                cpu_seconds = $p.TotalProcessorTime.TotalSeconds
                private_bytes = $p.PrivateMemorySize64
                working_set_bytes = $p.WorkingSet64
                handles = $p.HandleCount
                threads = $p.Threads.Count
            })
            $remaining = $DurationSeconds - $clock.Elapsed.TotalSeconds
            if ($remaining -le 0) { break }
            Start-Sleep -Milliseconds ([int][Math]::Max(1, [Math]::Min($IntervalMs, 1000 * $remaining)))
        } while ($true)
        $status = 'complete'
    } catch {
        $failure = $_.Exception.GetType().Name
    } finally {
        $clock.Stop()
        $summary = [ordered]@{
            schema = 1
            status = $status
            failure_type = $failure
            build_commit_label = $BuildCommit.ToLowerInvariant()
            attached_disk_sha256 = $hash
            host_class = $HostClass
            scenario = $Scenario
            os_version = [Environment]::OSVersion.Version.ToString()
            process_start_utc = $started.ToString('o')
            measurement_start_utc = $startUtc
            requested_seconds = $DurationSeconds
            interval_ms = $IntervalMs
            logical_processors_visible = $cpuCount
            sample_count = $rows.Count
        }
        if ($rows.Count -gt 0) {
            $rows | Export-Csv -LiteralPath (Join-Path $destination 'samples.csv') -Encoding UTF8 -NoTypeInformation -NoClobber
            $summary['private_bytes_last'] = $rows[$rows.Count-1].private_bytes
            $summary['working_set_bytes_last'] = $rows[$rows.Count-1].working_set_bytes
            $summary['private_bytes_peak_sampled'] = ($rows | Measure-Object private_bytes -Maximum).Maximum
            $summary['working_set_bytes_peak_sampled'] = ($rows | Measure-Object working_set_bytes -Maximum).Maximum
        }
        if ($rows.Count -ge 2) {
            $first = $rows[0]
            $last = $rows[$rows.Count-1]
            $elapsed = $last.elapsed_seconds - $first.elapsed_seconds
            $cpuDelta = $last.cpu_seconds - $first.cpu_seconds
            $summary['observed_seconds'] = $elapsed
            if ($elapsed -gt 0 -and $cpuDelta -ge 0) {
                $summary['cpu_percent_one_core_equivalent'] = 100 * $cpuDelta / $elapsed
                $summary['cpu_percent_normalized'] = 100 * $cpuDelta / $elapsed / $cpuCount
            } else {
                $status = 'partial'
                $summary['status'] = $status
                $summary['failure_type'] = 'InvalidCounterDelta'
            }
            $summary['handle_delta'] = $last.handles - $first.handles
            $summary['thread_delta'] = $last.threads - $first.threads
        }
        $summary | ConvertTo-Json -Depth 4 | Out-File -LiteralPath (Join-Path $destination 'summary.json') -Encoding utf8 -NoClobber
    }
    if ($status -ne 'complete') { throw 'Partial capture; inspect local evidence' }
    Write-Output 'Capture complete. This is a measurement, not a product PASS.'
} finally {
    $p.Dispose()
}

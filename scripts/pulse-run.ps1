# One controlled PULSE performance run: launch the launcher with the chosen
# environment, monitor system/GPU while the title runs, then score the run.
#
# Examples (PowerShell):
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag baseline -Baseline
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t6 -Threads 6
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t8 -Threads 8
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\pulse-run.ps1 -Tag auto-t10 -Threads 10
#
# Nothing in the install, config or saves is modified. The LARP_* variables
# are set only in this process, inherited by the launcher it starts and passed
# through to pulse.exe (none is a launcher-managed key).
param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [switch]$Baseline,
    [ValidateSet(6, 8, 10, 12)][int]$Threads = 8,
    [ValidateSet('auto', '1')][string]$DeferLists = 'auto',
    # Splits each deferred submission's time into placement, inline work and waits.
    [switch]$Breakdown,
    [string]$OutRoot = "$env:USERPROFILE\pulse-perf",
    [string]$Launcher = "$env:LOCALAPPDATA\PULSE\pulse-launcher.exe",
    [string]$LogPath = "$env:APPDATA\app.skuza.pulse\logs\launcher.log",
    [string]$NvidiaSmi = "$env:WINDIR\System32\nvidia-smi.exe",
    [int]$IntervalSeconds = 1,
    [int]$MaxMinutes = 25,
    [int]$LaunchWaitSeconds = 600,
    # A pulse.exe alive this long is the game: the launcher also starts it
    # briefly, and the title relaunches itself, so a short process or a gap
    # between processes is not the end of the session.
    [int]$StartGraceSeconds = 10,
    [int]$StopGraceSeconds = 20,
    [int]$SelfTestSeconds = 0
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path $LogPath)) {
    foreach ($candidate in @(
        "$env:APPDATA\app.yuouriii.pulse\logs\launcher.log",
        "$env:APPDATA\app.skuza.pulse\logs\launcher.log",
        "$env:APPDATA\app.skuza.vodka\logs\launcher.log"
    )) {
        if (Test-Path $candidate) { $LogPath = $candidate; break }
    }
}
$outDir = Join-Path $OutRoot $Tag
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$sysCsv = Join-Path $outDir "$Tag-system.csv"
$gpuCsv = Join-Path $outDir "$Tag-gpu.csv"
$slicePath = Join-Path $outDir "$Tag-launcher.log"
$scoreJson = Join-Path $outDir "$Tag-scorecard.json"
$summaryTxt = Join-Path $outDir "$Tag-summary.txt"
# A monitor left by an earlier run of this tag keeps the CSVs open: stop it
# before removing them (only one writing into this run's folder).
foreach ($monitor in Get-CimInstance Win32_Process -Filter "Name = 'typeperf.exe'" -ErrorAction SilentlyContinue) {
    if ($monitor.CommandLine -and $monitor.CommandLine.Contains($outDir)) {
        Stop-Process -Id $monitor.ProcessId -Force -ErrorAction SilentlyContinue
        Write-Host "Stopped a monitor left by an earlier run ($($monitor.ProcessId))."
    }
}
foreach ($f in @($sysCsv, $gpuCsv, $slicePath, $scoreJson, $summaryTxt)) {
    if (Test-Path $f) { Remove-Item -Force $f }
}

$python = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $python) { throw 'python was not found on PATH' }
if (-not (Test-Path $NvidiaSmi)) { throw "nvidia-smi not found at $NvidiaSmi" }
if ($SelfTestSeconds -eq 0 -and -not (Test-Path $Launcher)) { throw "Launcher not found at $Launcher" }

if ($SelfTestSeconds -eq 0) {
    $busy = Get-Process -Name 'pulse', 'pulse-launcher', 'larp-launcher', 'PULSE Launcher' -ErrorAction SilentlyContinue
    if ($busy) {
        $names = ($busy | ForEach-Object { "$($_.ProcessName)($($_.Id))" }) -join ', '
        throw "Close PULSE and the game before a run (found: $names). Environment overrides are per process."
    }
}

if ($Baseline) {
    $modeLine = 'baseline: no LARP_THIN_THREADS, no LARP_DEFER_LISTS (production defaults)'
} else {
    $modeLine = "LARP_THIN_THREADS=$Threads LARP_DEFER_LISTS=$DeferLists"
}
if ($Breakdown) { $modeLine += ' LARP_THIN_BREAKDOWN=1' }
Write-Host "Run '$Tag': $modeLine"
Write-Host "Output: $outDir"

# typeperf counters: system memory, paging, pagefile, disk latency and every core.
$cores = [Environment]::ProcessorCount
$counters = @(
    '\Memory\Available MBytes',
    '\Memory\Committed Bytes',
    '\Memory\Commit Limit',
    '\Memory\Pages Input/sec',
    '\Memory\Page Reads/sec',
    '\Memory\Page Faults/sec',
    '\Paging File(_Total)\% Usage',
    '\PhysicalDisk(_Total)\Avg. Disk sec/Read',
    '\PhysicalDisk(_Total)\Avg. Disk sec/Write',
    '\Processor(_Total)\% Processor Time'
)
for ($i = 0; $i -lt $cores; $i++) { $counters += "\Processor($i)\% Processor Time" }

$tpArgs = @()
foreach ($c in $counters) { $tpArgs += ('"' + $c + '"') }
$tpArgs += @('-f', 'CSV', '-si', "$IntervalSeconds", '-sc', '86400', '-o', "`"$sysCsv`"", '-y')
$tpOut = Join-Path $outDir 'typeperf.out.txt'
$tpErr = Join-Path $outDir 'typeperf.err.txt'
$typeperf = $null
$envChanged = $false
$gameStart = $null

function Sample-GpuCsv {
    param([string]$Path)
    try {
        $smi = & $NvidiaSmi --query-gpu=utilization.gpu,memory.used --format=csv,noheader,nounits 2>$null
        $parts = ($smi | Select-Object -First 1) -split ','
        $util = "$($parts[0].Trim())"
        $vram = "$($parts[1].Trim())"
    } catch { $util = ''; $vram = '' }
    $proc = Get-Process -Name 'pulse' -ErrorAction SilentlyContinue | Select-Object -First 1
    $ws = ''; $priv = ''
    if ($proc) {
        $ws = [math]::Round($proc.WorkingSet64 / 1MB)
        $priv = [math]::Round($proc.PrivateMemorySize64 / 1MB)
    }
    $ts = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ss.fff')
    Add-Content -Path $Path -Value "$ts,$util,$vram,$ws,$priv" -Encoding ASCII
}

try {
    Add-Content -Path $gpuCsv -Value 'timestamp,gpu_util_pct,vram_used_mb,pulse_ws_mb,pulse_private_mb' -Encoding ASCII
    $typeperf = Start-Process -FilePath 'typeperf.exe' -ArgumentList $tpArgs -WindowStyle Hidden -PassThru `
        -RedirectStandardOutput $tpOut -RedirectStandardError $tpErr
    Start-Sleep -Milliseconds 700

    if ($SelfTestSeconds -gt 0) {
        $deadline = (Get-Date).AddSeconds($SelfTestSeconds)
        while ((Get-Date) -lt $deadline) {
            Sample-GpuCsv -Path $gpuCsv
            Start-Sleep -Seconds $IntervalSeconds
        }
        Write-Host "Self-test sampled for $SelfTestSeconds s (no launcher started)."
        return
    }

    $logOffset = 0L
    if (Test-Path $LogPath) { $logOffset = (Get-Item $LogPath).Length }

    if ($Baseline) {
        Remove-Item Env:LARP_THIN_THREADS -ErrorAction SilentlyContinue
        Remove-Item Env:LARP_DEFER_LISTS -ErrorAction SilentlyContinue
    } else {
        $env:LARP_THIN_THREADS = "$Threads"
        $env:LARP_DEFER_LISTS = $DeferLists
        $envChanged = $true
    }
    if ($Breakdown) {
        $env:LARP_THIN_BREAKDOWN = '1'
        $envChanged = $true
    }

    Start-Process -FilePath $Launcher -WorkingDirectory (Split-Path $Launcher -Parent) | Out-Null
    Write-Host ''
    Write-Host 'PULSE is starting. Load your save, then drive the fixed test route when ready.'
    Write-Host "Waiting up to $LaunchWaitSeconds s for pulse.exe to appear..."

    $waitDeadline = (Get-Date).AddSeconds($LaunchWaitSeconds)
    $proc = $null
    while ((Get-Date) -lt $waitDeadline) {
        $proc = Get-Process -Name 'pulse' -ErrorAction SilentlyContinue |
            Where-Object { (Get-Date) - $_.StartTime -ge [TimeSpan]::FromSeconds($StartGraceSeconds) } |
            Select-Object -First 1
        if ($proc) { break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $proc) { throw 'pulse.exe did not start; nothing was scored. Was Play clicked in PULSE?' }

    $gameStart = Get-Date
    $maxEnd = $gameStart.AddMinutes($MaxMinutes)
    $lastSeen = Get-Date
    Write-Host "Game process $($proc.Id) started at $($gameStart.ToString('HH:mm:ss')). Recording... (close the game when done)"

    while ($true) {
        Sample-GpuCsv -Path $gpuCsv
        $alive = Get-Process -Name 'pulse' -ErrorAction SilentlyContinue
        if ($alive) { $lastSeen = Get-Date }
        elseif ((Get-Date) - $lastSeen -ge [TimeSpan]::FromSeconds($StopGraceSeconds)) { break }
        if ((Get-Date) -ge $maxEnd) { Write-Host 'MaxMinutes reached; stopping the run.'; break }
        Start-Sleep -Seconds $IntervalSeconds
    }
    $gameEnd = Get-Date
    $minutes = [math]::Round(($gameEnd - $gameStart).TotalMinutes, 2)
    Write-Host "pulse.exe exited at $($gameEnd.ToString('HH:mm:ss')) after $minutes min."
    Start-Sleep -Seconds 3
}
finally {
    if ($typeperf -and -not $typeperf.HasExited) {
        try { Stop-Process -Id $typeperf.Id -Force -ErrorAction SilentlyContinue } catch { }
    }
    if ($envChanged) {
        Remove-Item Env:LARP_THIN_THREADS -ErrorAction SilentlyContinue
        Remove-Item Env:LARP_DEFER_LISTS -ErrorAction SilentlyContinue
        Remove-Item Env:LARP_THIN_BREAKDOWN -ErrorAction SilentlyContinue
    }
}

if ($SelfTestSeconds -gt 0) { return }
if (-not (Test-Path $sysCsv) -or -not (Test-Path $gpuCsv)) { throw 'Monitor files were not written' }

# New part of launcher.log for this run (bytes from the offset recorded before launch).
if (Test-Path $LogPath) {
    $length = (Get-Item $LogPath).Length
    if ($length -lt $logOffset) { $logOffset = 0L }
    $in = [System.IO.File]::Open($LogPath, 'Open', 'Read', 'ReadWrite')
    try {
        $null = $in.Seek($logOffset, 'Begin')
        $out = [System.IO.File]::Create($slicePath)
        try { $in.CopyTo($out) } finally { $out.Dispose() }
    } finally { $in.Dispose() }
}

# Verify the overrides actually reached pulse.exe.
$logText = ''
if (Test-Path $slicePath) { $logText = [System.IO.File]::ReadAllText($slicePath) }
$listLines = [regex]::Matches($logText, 'deferred lists: list calls are written down[^\r\n]*') | ForEach-Object { $_.Value }
$autoLines = [regex]::Matches($logText, 'deferred lists \(auto\)[^\r\n]*') | ForEach-Object { $_.Value }
$appliedThreads = @()
foreach ($line in $listLines) {
    $m = [regex]::Match($line, 'threads=(\d+)')
    if ($m.Success) { $appliedThreads += $m.Groups[1].Value }
}

Write-Host ''
Write-Host '--- environment verification (from this run''s log) ---'
if ($listLines.Count -eq 0) {
    Write-Host 'FAIL: no "deferred lists" line in the log slice; the override was not observed.' -ForegroundColor Red
} else {
    foreach ($line in $listLines) { Write-Host "  $line" }
    if (-not $Baseline) {
        if ($appliedThreads -contains "$Threads") {
            Write-Host "OK: LARP_THIN_THREADS=$Threads applied" -ForegroundColor Green
        } else {
            Write-Host "FAIL: requested LARP_THIN_THREADS=$Threads but the log reports: $($appliedThreads -join ', ')" -ForegroundColor Red
        }
        if ($DeferLists -eq 'auto' -and $autoLines.Count -eq 0) {
            Write-Host 'WARN: LARP_DEFER_LISTS=auto asked but no "(auto)" line was logged (did the device start?)' -ForegroundColor Yellow
        }
    } else {
        Write-Host 'OK: baseline run (expected default threads=8 on this 16-thread CPU)' -ForegroundColor Green
    }
}
foreach ($line in ($autoLines | Select-Object -First 8)) { Write-Host "  $line" }
if ($autoLines.Count -gt 8) { Write-Host "  ... $($autoLines.Count) auto lines total" }

# Score this run.
& $python (Join-Path $PSScriptRoot 'pulse-scorecard.py') $slicePath `
    --system-csv $sysCsv --gpu-csv $gpuCsv --json $scoreJson --split-gap 0 2>&1 |
    Tee-Object -FilePath $summaryTxt
if ($LASTEXITCODE -ne 0) { throw 'pulse-scorecard.py failed' }
Write-Host ''
Write-Host "Saved: $scoreJson"
Write-Host "       $summaryTxt"

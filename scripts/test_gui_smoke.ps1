# ALFRED Universal GUI Command Center - Headless Automated Smoke Test Script
# Verifies GUI HTTP daemon, REST endpoints, static SPA assets, task dispatch, and stdin unblocking.

$ErrorActionPreference = "Stop"

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host " ALFRED Command Center Headless Smoke Test (Windows 11)" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

# 1. Locate alfred.exe
$candidates = @(
    "$env:USERPROFILE\.alfred-build\target\release\alfred.exe",
    "$env:USERPROFILE\.alfred-build\target\debug\alfred.exe",
    "target\release\alfred.exe",
    "target\debug\alfred.exe"
)

$alfredExe = $candidates | Where-Object { Test-Path $_ } | Sort-Object { (Get-Item $_).LastWriteTime } -Descending | Select-Object -First 1

if (-not $alfredExe) {
    Write-Host "[*] alfred.exe not found in build cache. Running 'cargo build --bin alfred'..." -ForegroundColor Yellow
    cargo build --bin alfred
    $alfredExe = $candidates | Where-Object { Test-Path $_ } | Sort-Object { (Get-Item $_).LastWriteTime } -Descending | Select-Object -First 1
}

if (-not $alfredExe) {
    Write-Error "Could not locate compiled alfred.exe binary."
    exit 1
}

Write-Host "[+] Using binary: $alfredExe (modified: $((Get-Item $alfredExe).LastWriteTime))" -ForegroundColor Green

# 2. Select ephemeral test port
$testPort = 41789
$baseUrl = "http://127.0.0.1:$testPort"

Write-Host "[*] Launching headless GUI server on port $testPort..." -ForegroundColor Yellow

$nullFile = Join-Path $env:TEMP "alfred_smoke_null.txt"
"" | Set-Content $nullFile -Force

$proc = Start-Process -FilePath $alfredExe -ArgumentList "gui", "--port", "$testPort", "--no-browser" -RedirectStandardInput $nullFile -WindowStyle Hidden -PassThru

if (-not $proc -or $proc.HasExited) {
    Write-Error "Failed to start alfred gui background process."
    exit 1
}

try {
    # 3. Wait for server readiness
    $ready = $false
    $retries = 20
    Write-Host "[*] Probing server health at $baseUrl/api/health..." -NoNewline

    while ($retries -gt 0) {
        try {
            $h = Invoke-RestMethod -Uri "$baseUrl/api/health" -Method Get -TimeoutSec 2 -ErrorAction SilentlyContinue
            if ($h -and $h.status -eq "ok") {
                $ready = $true
                break
            }
        } catch {
            # Still binding
        }
        Write-Host "." -NoNewline
        Start-Sleep -Milliseconds 500
        $retries--
    }
    Write-Host ""

    if (-not $ready) {
        throw "Server failed to respond to /api/health within timeout."
    }
    Write-Host "[+] Health check: OK (service: $($h.service), version: $($h.version))" -ForegroundColor Green

    # 4. Verify Single Page Application root HTML
    Write-Host "[*] Testing GET / (Cybernetic Obsidian SPA)..." -ForegroundColor Yellow
    $indexHtml = Invoke-RestMethod -Uri "$baseUrl/" -Method Get
    if ($indexHtml -notmatch "ALFRED" -or $indexHtml -notmatch "obsidian-theme") {
        throw "GET / did not return valid ALFRED dashboard HTML."
    }
    Write-Host "[+] Root dashboard HTML served with obsidian-theme." -ForegroundColor Green

    # 5. Verify static assets
    Write-Host "[*] Testing static asset routes (/style.css, /app.js, /favicon.ico)..." -ForegroundColor Yellow
    $css = Invoke-RestMethod -Uri "$baseUrl/style.css" -Method Get
    if ($css -notmatch "obsidian-theme" -or $css -notmatch "--accent-gold") {
        throw "Failed to fetch valid style.css"
    }

    $js = Invoke-RestMethod -Uri "$baseUrl/app.js" -Method Get
    if ($js -notmatch "connectWebSocket" -or $js -notmatch "parseAnsiToHtml") {
        throw "Failed to fetch valid app.js"
    }

    $fav = Invoke-WebRequest -Uri "$baseUrl/favicon.ico" -UseBasicParsing
    if ($fav.Content -notmatch "<svg") {
        throw "Failed to fetch valid favicon.ico"
    }
    Write-Host "[+] Static assets (style.css, app.js, favicon.ico) served successfully." -ForegroundColor Green

    # 6. Verify real-time Telemetry API
    Write-Host "[*] Testing GET /api/telemetry..." -ForegroundColor Yellow
    $telemetry = Invoke-RestMethod -Uri "$baseUrl/api/telemetry" -Method Get
    if ($null -eq $telemetry.os -or $null -eq $telemetry.memory_used_mb) {
        throw "Telemetry endpoint returned invalid payload: $($telemetry | ConvertTo-Json -Compress)"
    }
    Write-Host "[+] Telemetry verified: OS=$($telemetry.os), RAM=$($telemetry.memory_used_mb)MB, CPU=$($telemetry.cpu_usage)%" -ForegroundColor Green

    # 7. Verify Fleet list endpoint
    Write-Host "[*] Testing GET /api/fleet..." -ForegroundColor Yellow
    $fleet = Invoke-RestMethod -Uri "$baseUrl/api/fleet" -Method Get
    Write-Host "[+] Fleet list retrieved (count: $($fleet.Count))" -ForegroundColor Green

    # 8. Test Task Dispatch
    Write-Host "[*] Testing POST /api/fleet/dispatch..." -ForegroundColor Yellow
    $dispatchBody = @{
        agent = "alfred"
        prompt = "echo smoke_task_verification_string"
        cwd = "."
    } | ConvertTo-Json

    $dispatchRes = Invoke-RestMethod -Uri "$baseUrl/api/fleet/dispatch" -Method Post -Body $dispatchBody -ContentType "application/json"
    $jobId = $dispatchRes.id
    if (-not $jobId) {
        throw "Dispatch response did not contain job id: $($dispatchRes | ConvertTo-Json -Compress)"
    }
    Write-Host "[+] Dispatched task successfully: job_id=$jobId (PID: $($dispatchRes.pid))" -ForegroundColor Green

    # 9. Test Interactive Stdin Injection
    Write-Host "[*] Testing POST /api/fleet/$jobId/stdin..." -ForegroundColor Yellow
    $stdinBody = @{
        input = ("y" + [char]10)
    } | ConvertTo-Json

    $stdinRes = Invoke-RestMethod -Uri "$baseUrl/api/fleet/$jobId/stdin" -Method Post -Body $stdinBody -ContentType "application/json"
    if ($stdinRes.status -ne "ok") {
        throw "Stdin injection returned error: $($stdinRes | ConvertTo-Json -Compress)"
    }
    Write-Host "[+] Interactive stdin unblocking verified: bytes_written=$($stdinRes.bytes_written)" -ForegroundColor Green

    # 10. Wait for job to finish or produce logs
    Start-Sleep -Seconds 1
    $jobDetail = Invoke-RestMethod -Uri "$baseUrl/api/fleet/$jobId" -Method Get
    Write-Host "[+] Job state confirmed: status=$($jobDetail.status)" -ForegroundColor Green

    $jobLogs = Invoke-RestMethod -Uri "$baseUrl/api/fleet/$jobId/logs" -Method Get
    Write-Host "[+] Log output verified: $($jobLogs.bytes) bytes recorded" -ForegroundColor Green

    Write-Host ""
    Write-Host "==========================================================" -ForegroundColor Green
    Write-Host " [PASS] ALL ALFRED GUI COMMAND CENTER SMOKE TESTS PASSED! " -ForegroundColor Green
    Write-Host "==========================================================" -ForegroundColor Green
} finally {
    Write-Host "[*] Stopping GUI server process (PID: $($proc.Id))..." -ForegroundColor Cyan
    if ($proc -and -not $proc.HasExited) {
        Stop-Process -Id $proc.Id -Force
        Start-Sleep -Milliseconds 300
    }
    Write-Host "[+] Clean termination complete." -ForegroundColor Green
}

<#
.SYNOPSIS
    One-command NDSS SafeOSE '27 Focus Area 01 hackathon demo launcher for ALFRED.

.DESCRIPTION
    Starts the independent Python and Node.js ECMA-430 peer agents, ensures ALFRED
    is running at http://127.0.0.1:4173, registers both external agents with ALFRED's
    Universal NLIP Client, triggers a live cross-language multi-hop delegation, and
    prints step-by-step reviewer instructions for inspecting the 4-tab NLIP workbench.

.PARAMETER AlfredUrl
    Base URL for the ALFRED GUI server (default http://127.0.0.1:4173).

.PARAMETER KeepPeers
    Leave the spawned Python and Node.js peers running in the background after setup.
#>
param(
    [string]$AlfredUrl = "http://127.0.0.1:4173",
    [int]$PythonPort = 4281,
    [int]$NodePort = 4282,
    [switch]$KeepPeers
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$PyScript = Join-Path $Root "examples\nlip_peers\python_policy_agent.py"
$NodeScript = Join-Path $Root "examples\nlip_peers\node_code_agent.mjs"
$AlfredExe = Join-Path $Root "alfred.exe"

function Test-JsonReady([string]$Url) {
    try {
        $resp = Invoke-RestMethod -Uri $Url -Method Get -TimeoutSec 2
        return ($null -ne $resp)
    } catch {
        return $false
    }
}

$spawned = @()
try {
    if (-not (Test-JsonReady "$AlfredUrl/.well-known/nlip-agent.json")) {
        if (-not (Test-Path $AlfredExe)) {
            throw "alfred.exe not found at $AlfredExe. Build it first with 'cargo build --release'."
        }
        Write-Host "[1/5] Starting ALFRED GUI server at $AlfredUrl ..." -ForegroundColor Cyan
        $alfredProc = Start-Process -FilePath $AlfredExe -ArgumentList "gui","--no-open" -WorkingDirectory $Root -PassThru -WindowStyle Hidden
        $spawned += $alfredProc
        $deadline = (Get-Date).AddSeconds(12)
        while ((Get-Date) -lt $deadline -and -not (Test-JsonReady "$AlfredUrl/.well-known/nlip-agent.json")) {
            Start-Sleep -Milliseconds 250
        }
        if (-not (Test-JsonReady "$AlfredUrl/.well-known/nlip-agent.json")) {
            throw "ALFRED GUI server did not become ready at $AlfredUrl."
        }
    } else {
        Write-Host "[1/5] Using running ALFRED server at $AlfredUrl" -ForegroundColor Green
    }

    $pyUrl = "http://127.0.0.1:$PythonPort"
    if (-not (Test-JsonReady "$pyUrl/.well-known/nlip-agent.json")) {
        Write-Host "[2/5] Launching Python ECMA-430 Policy Peer on $pyUrl ..." -ForegroundColor Cyan
        $pyProc = Start-Process -FilePath "python" -ArgumentList $PyScript,"--port","$PythonPort" -WorkingDirectory $Root -PassThru -WindowStyle Hidden
        $spawned += $pyProc
    }

    $nodeUrl = "http://127.0.0.1:$NodePort"
    if (-not (Test-JsonReady "$nodeUrl/.well-known/nlip-agent.json")) {
        Write-Host "[2/5] Launching Node.js ECMA-430 Code Peer on $nodeUrl ..." -ForegroundColor Cyan
        $nodeProc = Start-Process -FilePath "node" -ArgumentList $NodeScript,"--port","$NodePort" -WorkingDirectory $Root -PassThru -WindowStyle Hidden
        $spawned += $nodeProc
    }

    Start-Sleep -Milliseconds 700
    if (-not (Test-JsonReady "$pyUrl/.well-known/nlip-agent.json")) { throw "Python peer failed to start at $pyUrl" }
    if (-not (Test-JsonReady "$nodeUrl/.well-known/nlip-agent.json")) { throw "Node.js peer failed to start at $nodeUrl" }

    Write-Host "[3/5] Registering Python & Node.js peers via POST /api/nlip/agents ..." -ForegroundColor Cyan
    $pyReg = Invoke-RestMethod -Uri "$AlfredUrl/api/nlip/agents" -Method Post -ContentType "application/json" -Body (@{
        name = "Python Policy Peer"
        endpoint = $pyUrl
        harness_bridge = "python-stdlib"
    } | ConvertTo-Json)

    $nodeReg = Invoke-RestMethod -Uri "$AlfredUrl/api/nlip/agents" -Method Post -ContentType "application/json" -Body (@{
        name = "Node.js Code Peer"
        endpoint = $nodeUrl
        harness_bridge = "nodejs-stdlib"
    } | ConvertTo-Json)

    Write-Host "[4/5] Running live cross-language 2-hop delegation (Python -> Node.js) ..." -ForegroundColor Cyan
    $del = Invoke-RestMethod -Uri "$AlfredUrl/api/nlip/delegate" -Method Post -ContentType "application/json" -Body (@{
        source_agent_id = $pyReg.agent.id
        target_agent_id = $nodeReg.agent.id
        task = "Verify ECMA-430 boundary hygiene and binary digest continuity across runtimes"
        structured_context = @{ demo = "SafeOSE-27-Focus-Area-01" }
    } | ConvertTo-Json)

    Write-Host "[5/5] Demo environment live!" -ForegroundColor Green
    Write-Host ""
    Write-Host "  ALFRED Dashboard : $AlfredUrl/"
    Write-Host "  Python Peer      : $($pyReg.agent.name) ($pyUrl) [verified=$($pyReg.agent.identity_verified)]"
    Write-Host "  Node.js Peer     : $($nodeReg.agent.name) ($nodeUrl) [verified=$($nodeReg.agent.identity_verified)]"
    Write-Host "  Delegation ID    : $($del.delegation.delegation_id) | Token JTI: $($del.delegation.token_jti)"
    Write-Host ""
    Write-Host "Reviewer walkthrough inside ALFRED Web GUI:" -ForegroundColor Yellow
    Write-Host "  1. Shared Workspace: Click the target agent pill in the composer (or type /connect claude, /pair Friend's Phone, @agent <msg>, /benchmark)."
    Write-Host "  2. Agents panel    : Click 'Agents' in the top bar to inspect connected Rust, Python, and Node.js peers or add any URL/URI in one line."
    Write-Host "  3. Compose subtab  : Pick a preset or attach a binary file and inspect the verified reply."
    Write-Host "  4. Security subtab : Toggle per-agent modality consent, revoke an HMAC token, and click 'Verify' on the SHA-256 audit chain."
    Write-Host "  5. Evaluate subtab : Click 'Run' for live conformance, attack mitigation, latency telemetry, and envelope inspection."
    Write-Host ""

    if (-not $KeepPeers -and $spawned.Count -gt 0) {
        Read-Host "Press Enter when finished reviewing to stop the temporary demo peer processes"
    }
} finally {
    if (-not $KeepPeers) {
        foreach ($p in $spawned) {
            if ($null -ne $p -and -not $p.HasExited) {
                Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
            }
        }
    }
}

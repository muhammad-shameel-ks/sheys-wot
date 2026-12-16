# sheys-wot installer for Windows (native; no WSL needed).
#
#   irm https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main/install.ps1 | iex
#
# Installs wot.exe + wotd.exe into %LOCALAPPDATA%\wot\bin (added to your user PATH) after checking
# the archive against the release's SHA256SUMS. No admin rights needed. The agent's shell tool
# needs bash, so Git for Windows is installed (via winget) if it is missing.
#
# Environment: WOT_VERSION (default: newest release, pre-releases included), WOT_DESKTOP=1 (also
# install the desktop app), WOT_REPO, WOT_INSTALL_DIR, WOT_BASE_URL (testing/mirrors).

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest's own bar is slow; we draw ours
try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.ServicePointManager]::SecurityProtocol } catch {}

$Repo = if ($env:WOT_REPO) { $env:WOT_REPO } else { 'muhammad-shameel-ks/sheys-wot' }
$Dest = if ($env:WOT_INSTALL_DIR) { $env:WOT_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'wot\bin' }
$Target = 'x86_64-pc-windows-msvc'   # also what Windows on ARM runs, under emulation

$Utf8 = $false
try { $Utf8 = [Console]::OutputEncoding.WebName -match 'utf' } catch {}
$Frames = if ($Utf8) { '⠋','⠙','⠹','⠸','⠼','⠴','⠦','⠧','⠇','⠏' } else { '|','/','-','\' }
$Ok   = if ($Utf8) { '✔' } else { '+' }
$Bad  = if ($Utf8) { '✘' } else { 'x' }
$Full = if ($Utf8) { '█' } else { '#' }
$Empty = if ($Utf8) { '░' } else { '-' }
$Fancy = -not [Console]::IsOutputRedirected -and -not $env:NO_COLOR

function Clear-Line { if ($Fancy) { Write-Host -NoNewline ("`r" + (' ' * 100) + "`r") } }
function Done($msg) { Clear-Line; Write-Host "  $Ok " -ForegroundColor Green -NoNewline; Write-Host $msg }
function Fail($msg) { Clear-Line; Write-Host "  $Bad $msg" -ForegroundColor Red; try { [Console]::CursorVisible = $true } catch {}; exit 1 }
function Human($n) { if ($n -ge 1MB) { '{0:N1} MB' -f ($n / 1MB) } else { '{0:N0} KB' -f ($n / 1KB) } }

# Run $Work in a background job behind a spinner. Returns its output; exits on failure.
function Step($label, [scriptblock]$Work, $ArgList = @()) {
    $job = Start-Job -ScriptBlock $Work -ArgumentList $ArgList
    $i = 0
    if ($Fancy) { try { [Console]::CursorVisible = $false } catch {} }
    while ($job.State -eq 'Running') {
        if ($Fancy) { Write-Host -NoNewline ("`r  {0} {1}" -f $Frames[$i++ % $Frames.Count], $label) -ForegroundColor Cyan }
        Start-Sleep -Milliseconds 80
    }
    if ($Fancy) { try { [Console]::CursorVisible = $true } catch {} }
    $out = Receive-Job $job -ErrorAction SilentlyContinue -ErrorVariable err 2>&1
    $failed = $job.State -ne 'Completed' -or $err
    Remove-Job $job -Force
    if ($failed) { Fail "$label`n    $(($out, $err) -join ' ')" }
    Done $label
    return $out
}

# Download $Url to $OutFile with an animated progress bar driven by the growing file.
function Download($Url, $OutFile, $Size) {
    $job = Start-Job -ScriptBlock {
        param($u, $o)
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -Uri $u -OutFile $o -UseBasicParsing
    } -ArgumentList $Url, $OutFile
    $i = 0; $t0 = Get-Date
    if ($Fancy) { try { [Console]::CursorVisible = $false } catch {} }
    while ($job.State -eq 'Running') {
        $have = if (Test-Path $OutFile) { (Get-Item $OutFile).Length } else { 0 }
        if ($Fancy) {
            $f = $Frames[$i++ % $Frames.Count]
            if ($Size -gt 0) {
                $pct = [Math]::Min(100, [int]($have * 100 / $Size)); $fill = [int]($pct * 24 / 100)
                $bar = ($Full * $fill) + ($Empty * (24 - $fill))
                Write-Host -NoNewline ("`r  $f downloading $bar {0,3}%  {1} / {2}   " -f $pct, (Human $have), (Human $Size)) -ForegroundColor Cyan
            } else {
                Write-Host -NoNewline ("`r  $f downloading  {0}   " -f (Human $have)) -ForegroundColor Cyan
            }
        }
        Start-Sleep -Milliseconds 60
    }
    if ($Fancy) { try { [Console]::CursorVisible = $true } catch {} }
    Receive-Job $job -ErrorAction SilentlyContinue -ErrorVariable err 2>&1 | Out-Null
    $failed = $job.State -ne 'Completed' -or $err
    Remove-Job $job -Force
    if ($failed) { Fail "download failed: $Url`n    $err" }
    Done ("downloaded ({0}, {1:N0}s)" -f (Human (Get-Item $OutFile).Length), ((Get-Date) - $t0).TotalSeconds)
}

# ---- banner -----------------------------------------------------------------------------------
Write-Host ''
Write-Host '  sheys-wot' -ForegroundColor Cyan -NoNewline
Write-Host '  self-hosted multi-agent daemon' -ForegroundColor DarkGray
Write-Host ''
Done "detected $Target"

# ---- version ----------------------------------------------------------------------------------
if ($env:WOT_VERSION) {
    $Tag = 'v' + $env:WOT_VERSION.TrimStart('v')
} elseif ($env:WOT_BASE_URL) {
    Fail 'set WOT_VERSION together with WOT_BASE_URL'
} else {
    # /releases/latest skips pre-releases, so list instead and take the newest tag.
    $Tag = Step 'finding the newest release' {
        param($repo)
        (Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases?per_page=1" -UseBasicParsing)[0].tag_name
    } $Repo
}
Done "version $Tag"

# ---- download + verify ------------------------------------------------------------------------
$Base = if ($env:WOT_BASE_URL) { $env:WOT_BASE_URL } else { "https://github.com/$Repo/releases/download/$Tag" }
$Tmp = Join-Path ([IO.Path]::GetTempPath()) ("wot-install-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $Tmp | Out-Null
$wasRunning = $false
try {
    try { Invoke-WebRequest -Uri "$Base/SHA256SUMS" -OutFile "$Tmp\SHA256SUMS" -UseBasicParsing }
    catch { Fail "no SHA256SUMS at $Base (does release $Tag exist?)" }
    $sums = Get-Content "$Tmp\SHA256SUMS"

    # Fetch PREFIX-$Tag-$Target.zip, verify, return the extracted folder.
    function Get-Archive($Prefix) {
        $name = "$Prefix-$Tag-$Target"
        $line = $sums | Where-Object { $_ -match "^([0-9a-f]{64})\s+\*?$([regex]::Escape($name))\.zip$" } | Select-Object -First 1
        if (-not $line) { Fail "release $Tag has no $Prefix build for $Target" }
        $expect = $Matches[1]
        $size = 0
        try { $size = [int64](Invoke-WebRequest -Uri "$Base/$name.zip" -Method Head -UseBasicParsing).Headers['Content-Length'] } catch {}
        Download "$Base/$name.zip" "$Tmp\$name.zip" $size
        $got = (Get-FileHash "$Tmp\$name.zip" -Algorithm SHA256).Hash.ToLower()
        if ($got -ne $expect) { Fail "checksum mismatch for $name.zip" }
        Done 'verified SHA-256'
        Step 'unpacking' { param($z, $d) Expand-Archive -Path $z -DestinationPath $d -Force } @("$Tmp\$name.zip", $Tmp) | Out-Null
        return "$Tmp\$name"
    }

    # A running daemon holds wotd.exe open; stop it before replacing the binaries.
    $wotExe = Join-Path $Dest 'wot.exe'
    if (Test-Path $wotExe) {
        & $wotExe daemon status *> $null
        if ($LASTEXITCODE -eq 0) { $wasRunning = $true; & $wotExe daemon stop *> $null }
    }

    $src = Get-Archive 'sheys-wot'
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Copy-Item "$src\wot.exe", "$src\wotd.exe" -Destination $Dest -Force
    Done "installed wot.exe + wotd.exe to $Dest"

    if ($env:WOT_DESKTOP -eq '1') {
        $dsrc = Get-Archive 'wot-desktop'
        Copy-Item "$dsrc\wot-desktop.exe" -Destination $Dest -Force
        Done 'installed wot-desktop.exe'
    }
} finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}

# ---- PATH -------------------------------------------------------------------------------------
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$onPath = ($userPath -split ';') -contains $Dest
if (-not $onPath) {
    [Environment]::SetEnvironmentVariable('Path', ("$userPath;$Dest").TrimStart(';'), 'User')
    Done "added $Dest to your PATH"
}
$env:Path = "$env:Path;$Dest"

# ---- bash for the agent's shell tool ----------------------------------------------------------
function Find-GitBash {
    foreach ($d in @($env:ProgramFiles, ${env:ProgramFiles(x86)}, (Join-Path $env:LOCALAPPDATA 'Programs'))) {
        if ($d -and (Test-Path (Join-Path $d 'Git\bin\bash.exe'))) { return $true }
    }
    return $false
}
if (-not (Find-GitBash)) {
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        Step 'installing Git for Windows (the agent shell needs bash)' {
            winget install -e --id Git.Git --silent --accept-package-agreements --accept-source-agreements | Out-Null
        } | Out-Null
    } else {
        Write-Host '  ! Git for Windows is missing: install it from https://gitforwindows.org so wots can run shell commands.' -ForegroundColor Yellow
    }
}

# ---- done -------------------------------------------------------------------------------------
if ($wasRunning) { & (Join-Path $Dest 'wot.exe') daemon start *> $null; Done 'restarted the daemon' }
$ver = (& (Join-Path $Dest 'wot.exe') --version) 2>$null
Write-Host ''
Done "installed $ver"
Write-Host ''
if (-not $onPath) { Write-Host '  Open a new terminal so `wot` is on your PATH.' -ForegroundColor Yellow; Write-Host '' }
if ($env:WOT_DESKTOP -eq '1') {
    Write-Host '  Next:  wot-desktop        # the app; it walks you through setup'
    Write-Host '         wot setup          # or stay in the terminal'
} else {
    Write-Host '  Next:  wot setup          # API key, name your default wot'
    Write-Host '         wot chat "hi"'
    Write-Host '         $env:WOT_DESKTOP=1 and re-run for the desktop app' -ForegroundColor DarkGray
}
Write-Host ''
Write-Host "  Early beta: expect rough edges. Issues: https://github.com/$Repo/issues" -ForegroundColor DarkGray
Write-Host ''

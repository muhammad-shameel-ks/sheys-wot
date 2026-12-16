# sheys-wot installer for Windows.
#
#   irm https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main/install.ps1 | iex
#
# wot/wotd are Unix programs (Unix sockets, bash tool), so on Windows they run inside WSL2. This
# script installs the Linux build into your default WSL distro (via install.sh) and adds a `wot`
# command to Windows that forwards to it. Native Windows builds are not available yet.
#
# Environment: WOT_VERSION, WOT_REPO as in install.sh.

$ErrorActionPreference = 'Stop'
$Repo = if ($env:WOT_REPO) { $env:WOT_REPO } else { 'muhammad-shameel-ks/sheys-wot' }
$Frames = '|', '/', '-', '\'
try { if ([Console]::OutputEncoding.WebName -match 'utf') { $Frames = '⠋','⠙','⠹','⠸','⠼','⠴','⠦','⠧','⠇','⠏' } } catch {}
$Ok = if ($Frames.Count -gt 4) { '✔' } else { '+' }
$Bad = if ($Frames.Count -gt 4) { '✘' } else { 'x' }
$Interactive = -not [Console]::IsOutputRedirected

function Fail($msg) { Write-Host "  $Bad $msg" -ForegroundColor Red; exit 1 }

# Run a script block as a job behind an animated spinner; returns the job output.
function Step($label, [scriptblock]$Work, $ArgList = @()) {
    $job = Start-Job -ScriptBlock $Work -ArgumentList $ArgList
    $i = 0
    if ($Interactive) { try { [Console]::CursorVisible = $false } catch {} }
    while ($job.State -eq 'Running') {
        if ($Interactive) { Write-Host -NoNewline ("`r  {0} {1}" -f $Frames[$i++ % $Frames.Count], $label) -ForegroundColor Cyan }
        Start-Sleep -Milliseconds 80
    }
    if ($Interactive) { try { [Console]::CursorVisible = $true } catch {} }
    $out = Receive-Job $job -ErrorAction SilentlyContinue 2>&1
    $failed = $job.State -ne 'Completed'
    Remove-Job $job -Force
    if ($Interactive) { Write-Host -NoNewline "`r$(' ' * 78)`r" }
    if ($failed) { Write-Host "  $Bad $label" -ForegroundColor Red; $out | ForEach-Object { Write-Host "    $_" }; exit 1 }
    Write-Host "  $Ok $label" -ForegroundColor Green
    return $out
}

Write-Host ''
Write-Host '  sheys-wot' -ForegroundColor Cyan -NoNewline
Write-Host '  self-hosted multi-agent daemon' -ForegroundColor DarkGray
Write-Host ''

# ---- WSL --------------------------------------------------------------------------------------
if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) {
    Fail "WSL2 is required. In an admin PowerShell run: wsl --install   (then reboot and re-run this installer)"
}
$distros = (& wsl.exe -l -q 2>$null) -join '' -replace "`0", ''
if (-not $distros.Trim()) {
    Fail "WSL has no Linux distribution yet. Run: wsl --install -d Ubuntu   (then reboot, open Ubuntu once, and re-run this installer)"
}
Write-Host "  $Ok WSL2 found" -ForegroundColor Green

# ---- install the Linux build inside WSL -------------------------------------------------------
$ver = if ($env:WOT_VERSION) { "WOT_VERSION='$($env:WOT_VERSION)'; export WOT_VERSION" } else { ':' }
# The script goes in on stdin (no quoting trouble) and never pipes curl into sh, which would turn a
# missing curl into a silent "success".
$script = @"
set -e
$ver
WOT_REPO='$Repo'; export WOT_REPO NO_COLOR=1
if command -v curl >/dev/null 2>&1; then get='curl -fsSL -o'
elif command -v wget >/dev/null 2>&1; then get='wget -q -O'
else echo 'neither curl nor wget is installed in this WSL distro. Install one (Debian/Ubuntu: sudo apt update && sudo apt install -y curl) and re-run.'; exit 1; fi
t=`$(mktemp)
`$get "`$t" https://raw.githubusercontent.com/$Repo/main/install.sh
sh "`$t"
rm -f "`$t"
test -x "`$HOME/.local/bin/wot" || { echo "install finished but `$HOME/.local/bin/wot is missing"; exit 1; }
"@ -replace "`r`n", "`n"
$log = Step 'installing wot + wotd in WSL' {
    param($sc)
    $o = $sc | & wsl.exe -e sh -s 2>&1 | ForEach-Object { "$_" -replace "`0", '' }
    if ($LASTEXITCODE -ne 0) { throw ($o -join "`n") }
    $o
} $script

# ---- `wot` / `wotd` on the Windows PATH -------------------------------------------------------
$bin = Join-Path $env:LOCALAPPDATA 'wot\bin'
New-Item -ItemType Directory -Force -Path $bin | Out-Null
foreach ($n in 'wot', 'wotd') {
    # No -e: the default shell expands ~ and `exec` keeps exit codes and the TTY.
    Set-Content -Encoding ASCII -Path (Join-Path $bin "$n.cmd") -Value "@wsl.exe exec ~/.local/bin/$n %*"
}
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($userPath -split ';') -notcontains $bin) {
    [Environment]::SetEnvironmentVariable('Path', "$userPath;$bin".TrimStart(';'), 'User')
    $env:Path += ";$bin"
    $newPath = $true
}
Write-Host "  $Ok added wot to $bin" -ForegroundColor Green

$version = ($log | Select-String -Pattern 'installed (.+)$' | Select-Object -Last 1)
Write-Host ''
if ($version) { Write-Host "  $Ok $($version.Matches[0].Value)" -ForegroundColor Green; Write-Host '' }
if ($newPath) { Write-Host '  Open a new terminal so `wot` is on your PATH.' -ForegroundColor Yellow; Write-Host '' }
Write-Host '  Next:  wot setup        # API key, name your default wot'
Write-Host '         wot chat "hi"'
Write-Host ''
Write-Host "  Early beta, running in WSL2. Issues: https://github.com/$Repo/issues" -ForegroundColor DarkGray
Write-Host ''

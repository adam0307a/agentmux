#Requires -Version 5.1
<#
.SYNOPSIS
  Install or update agentmux (single-binary Rust TUI/CLI/MCP orchestrator) on Windows.
.EXAMPLE
  irm https://raw.githubusercontent.com/adam0307a/agentmux/main/scripts/install.ps1 | iex
#>
$ErrorActionPreference = "Stop"

$Repo = "adam0307a/agentmux"
$InstallDir = if ($env:AGENTMUX_INSTALL_DIR) { $env:AGENTMUX_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "agentmux\bin" }

Write-Host "Fetching latest agentmux release from GitHub..." -ForegroundColor Cyan
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "agentmux-installer" }
$tag = $release.tag_name
if (-not $tag) { throw "Could not determine latest release tag." }

$assetName = "agentmux-$tag-windows-x86_64.zip"
$downloadUrl = "https://github.com/$Repo/releases/download/$tag/$assetName"
$sumsUrl = "https://github.com/$Repo/releases/download/$tag/SHA256SUMS.txt"

$tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("agentmux-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null

try {
    $zipPath = Join-Path $tmpDir $assetName
    Write-Host "Downloading $assetName ($tag)..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $downloadUrl -OutFile $zipPath -UseBasicParsing

    try {
        $sumsText = (Invoke-WebRequest -Uri $sumsUrl -UseBasicParsing).Content
        $expectedLine = ($sumsText -split "`n") | Where-Object { $_ -match [regex]::Escape($assetName) } | Select-Object -First 1
        if ($expectedLine) {
            $expectedHash = ($expectedLine.Trim() -split "\s+")[0].ToLowerInvariant()
            $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($expectedHash -ne $actualHash) {
                throw "SHA256 checksum mismatch for $assetName (expected $expectedHash, got $actualHash)"
            }
            Write-Host "SHA256 verified." -ForegroundColor Green
        }
    } catch {
        Write-Warning "Skipping SHA256 verification: $_"
    }

    $extractDir = Join-Path $tmpDir "out"
    Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

    $exe = Get-ChildItem -Path $extractDir -Recurse -Filter "agentmux.exe" | Select-Object -First 1
    if (-not $exe) { throw "agentmux.exe not found inside $assetName" }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $destExe = Join-Path $InstallDir "agentmux.exe"
    Copy-Item -Path $exe.FullName -Destination $destExe -Force

    # Ensure InstallDir is in User PATH
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $segments = @()
    if ($userPath) { $segments = $userPath -split ";" | Where-Object { $_.Trim() -ne "" } }
    $alreadyPresent = $segments | Where-Object { $_.TrimEnd('\') -ieq $InstallDir.TrimEnd('\') }
    if (-not $alreadyPresent) {
        $newPath = if ($userPath) { "$userPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        $env:Path = "$env:Path;$InstallDir"
        Write-Host "Added $InstallDir to your User PATH." -ForegroundColor Green
    }

    Write-Host ""
    Write-Host "Installed agentmux $tag -> $destExe" -ForegroundColor Green
    Write-Host "Run 'agentmux tui' to launch the terminal UI, or 'agentmux doctor' to check your CLIs." -ForegroundColor Cyan
} finally {
    Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}

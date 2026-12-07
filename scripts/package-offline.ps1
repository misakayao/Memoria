<#
.SYNOPSIS
    一键打包知微（Memoria）Windows 离线分发包：
    - Release 二进制（memoria.exe / memoria-daemon.exe / memoria-server.exe）
    - 已构建的 React 本地与企业管理端静态文件
    - 可选预装本地离线 ONNX 小模型（BGE-small-zh-v1.5）
    - 双击启动脚本 start-memoria.bat
.EXAMPLE
    .\scripts\package-offline.ps1
    .\scripts\package-offline.ps1 -WithOnnxModel
#>
param(
    [switch]$WithOnnxModel,
    [string]$OutDir = ".\dist\memoria-windows-x64"
)

$ErrorActionPreference = "Stop"

Write-Host "1. Building Rust binaries..." -ForegroundColor Cyan
if ($WithOnnxModel) {
    cargo build --release --workspace --features memoria-embedding/fastembed
} else {
    cargo build --release --workspace
}

Write-Host "2. Building React consoles..." -ForegroundColor Cyan
Push-Location frontend
if (Get-Command bun -ErrorAction SilentlyContinue) {
    bun install
    bun run --filter '*' build
} else {
    npm install
    npm run build
}
Pop-Location

Write-Host "3. Assembling offline package at $OutDir ..." -ForegroundColor Cyan
if (Test-Path $OutDir) { Remove-Item -Recurse -Force $OutDir }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path "$OutDir\frontend\apps\local-console\dist" | Out-Null
New-Item -ItemType Directory -Force -Path "$OutDir\frontend\apps\enterprise-console\dist" | Out-Null

Copy-Item ".\target\release\memoria.exe" "$OutDir\"
Copy-Item ".\target\release\memoria-daemon.exe" "$OutDir\"
Copy-Item ".\target\release\memoria-server.exe" "$OutDir\"
Copy-Item -Recurse ".\frontend\apps\local-console\dist\*" "$OutDir\frontend\apps\local-console\dist\"
Copy-Item -Recurse ".\frontend\apps\enterprise-console\dist\*" "$OutDir\frontend\apps\enterprise-console\dist\"
Copy-Item ".\README.md" "$OutDir\"

if ($WithOnnxModel) {
    & ".\scripts\fetch-local-model.ps1" -OutDir "$OutDir\models\bge-small-zh-v1.5"
}

@"
@echo off
title 知微 Memoria Local Daemon
echo 启动知微 (Memoria) 本地记忆守护进程...
start "" /B "%~dp0memoria-daemon.exe" --port 3721
timeout /t 2 /nobreak >nul
"%~dp0memoria.exe" console --open
pause
"@ | Set-Content -Encoding UTF8 "$OutDir\start-memoria.bat"

$zipPath = "$OutDir.zip"
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
Compress-Archive -Path "$OutDir\*" -DestinationPath $zipPath

Write-Host "`nOffline bundle ready: $zipPath" -ForegroundColor Green

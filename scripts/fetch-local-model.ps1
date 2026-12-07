<#
.SYNOPSIS
    下载 BAAI/bge-small-zh-v1.5 ONNX 离线小模型到本地目录，用于知微（Memoria）预装离线分发。
.EXAMPLE
    .\scripts\fetch-local-model.ps1
    .\scripts\fetch-local-model.ps1 -Mirror "https://huggingface.co" -OutDir ".\models\bge-small-zh-v1.5"
#>
param(
    [string]$Mirror = "https://hf-mirror.com",
    [string]$Repo = "Xenova/bge-small-zh-v1.5",
    [string]$OutDir = ".\models\bge-small-zh-v1.5"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$files = @(
    @{ Remote = "onnx/model_quantized.onnx"; Local = "model.onnx" },
    @{ Remote = "tokenizer.json";            Local = "tokenizer.json" },
    @{ Remote = "config.json";               Local = "config.json" },
    @{ Remote = "special_tokens_map.json";   Local = "special_tokens_map.json" },
    @{ Remote = "tokenizer_config.json";     Local = "tokenizer_config.json" }
)

foreach ($f in $files) {
    $url = "$Mirror/$Repo/resolve/main/$($f.Remote)"
    $dst = Join-Path $OutDir $f.Local
    Write-Host "Downloading $url -> $dst"
    Invoke-WebRequest -Uri $url -OutFile $dst
}

Write-Host "`nDone! Offline ONNX model ready at: $OutDir" -ForegroundColor Green
Write-Host "Build with ONNX support: cargo build --release --features memoria-embedding/fastembed"
Write-Host "Then select 'onnx' in Personal Memory Console -> Embedding 与索引."

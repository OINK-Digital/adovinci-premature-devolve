$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
if (Test-Path "$HOME\.cargo\bin\cargo.exe") { $env:Path = "$HOME\.cargo\bin;$env:Path" }
foreach ($tool in @('cargo','ffmpeg','ffprobe')) { Get-Command $tool | Out-Null }
cargo build --release --locked --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw "Rust compilation failed" }
$dest = New-Item -ItemType Directory -Force -Path "dist\AdoVinci"
Copy-Item -LiteralPath "target\x86_64-pc-windows-msvc\release\adovinci.exe" -Destination $dest.FullName
Copy-Item -LiteralPath "README.md" -Destination $dest.FullName
$docs = New-Item -ItemType Directory -Force -Path (Join-Path $dest.FullName 'docs')
Copy-Item -Path 'docs/*.md' -Destination $docs.FullName
$scripts = New-Item -ItemType Directory -Force -Path (Join-Path $dest.FullName 'scripts')
Copy-Item -LiteralPath 'scripts/install-transcription.ps1' -Destination $scripts.FullName
$files = @($scripts.FullName,(Join-Path $dest.FullName 'README.md'),(Join-Path $dest.FullName 'adovinci.exe'),$docs.FullName)
Compress-Archive -Path $files -DestinationPath "dist\AdoVinci-windows-x64.zip" -Force
Write-Output "$($dest.FullName)\adovinci.exe"

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
if (Test-Path "$HOME\.cargo\bin\cargo.exe") { $env:Path = "$HOME\.cargo\bin;$env:Path" }
foreach ($tool in @('cargo','ffmpeg','ffprobe')) { Get-Command $tool | Out-Null }
cargo build --release --locked --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw "Rust compilation failed" }
$dest = New-Item -ItemType Directory -Force -Path "dist\AdoVinci"
Copy-Item -LiteralPath "target\x86_64-pc-windows-msvc\release\adovinci.exe" -Destination $dest.FullName
$files = @(
    'skills/adovinci-video-editing/SKILL.md', 'skills/adovinci-video-editing/agents/openai.yaml',
    'docs/AGENT-GUIDE.md', 'docs/images/open-project.png', 'docs/images/codex-button.png',
    'docs/images/editing-brief.png',
    'README.md', 'LICENSE', 'docs/API.md', 'docs/EDITORIAL.md', 'docs/STATUS.md',
    'docs/PLAN.md', 'docs/brief.md', 'docs/MACOS.md', 'docs/THIRD_PARTY.md',
    'docs/WINDOWS-NOTICES.txt', 'scripts/install-transcription.ps1', 'scripts/install-graphics.ps1'
)
foreach ($file in $files) {
    $path = Join-Path $dest.FullName $file
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    Copy-Item -LiteralPath $file -Destination $path
}
# Never recursively archive a working preview. It can contain private files.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = Join-Path $dest.Parent.FullName 'AdoVinci-windows-x64.zip'
$temp = "$zip.$([guid]::NewGuid()).tmp"
$archive = [IO.Compression.ZipFile]::Open($temp, 'Create')
try {
    foreach ($file in @('adovinci.exe') + $files) {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $archive, (Join-Path $dest.FullName $file), $file
        ) | Out-Null
    }
} finally {
    $archive.Dispose()
}
Move-Item -LiteralPath $temp -Destination $zip -Force
Write-Output "$($dest.FullName)\adovinci.exe"

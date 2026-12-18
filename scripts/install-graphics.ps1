$ErrorActionPreference = 'Stop'
$runtime = Join-Path $env:LOCALAPPDATA 'AdoVinci/Graphics/4.0.539'
New-Item -ItemType Directory -Force -Path $runtime | Out-Null
Push-Location -LiteralPath $runtime
try {
    npm.cmd install --no-fund --no-audit --ignore-scripts --save-exact remotion@4.0.539 @remotion/renderer@4.0.539 @remotion/bundler@4.0.539 react@19.2.0 react-dom@19.2.0
    if ($LASTEXITCODE -ne 0) { throw 'Graphics runtime installation failed' }
} finally {
    Pop-Location
}

# Build the optional in-process renderer for the portable x64 preview.
param([string]$Stage = 'target/native/runtime')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
if (Get-Process adovinci -ErrorAction SilentlyContinue) { throw 'Close AdoVinci before compiling.' }
New-Item -ItemType Directory -Force target/native,$Stage | Out-Null
function Get-VerifiedSdk($name, $uri, $hash) {
    $zip = "target/native/$name.zip"
    if (!(Test-Path $zip)) {
        curl.exe -fLsS --retry 2 -o $zip $uri
        if ($LASTEXITCODE) {throw "Could not fetch $name"}
    }
    if ((Get-FileHash $zip).Hash -ne $hash) {throw "Unexpected $name archive. Check upstream release and update the pinned digest."}
    New-Item -ItemType Directory -Force "target/native/$name" | Out-Null
    tar -xf $zip -C "target/native/$name"
    if ($LASTEXITCODE) {throw "Could not extract $name"}
}
Get-VerifiedSdk mpv 'https://github.com/mpv-player/mpv/releases/download/v0.42.0/libmpv-v0.42.0-x86_64-w64-mingw32-lgpl.zip' '8e5f77430efc53ef175804ba6618527e3af0448a0dcabf04d3cc72659d1a6fce'
Get-VerifiedSdk ff-8.1.4 'https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-21-12-44/ffmpeg-n8.1.4-43-gfc652537fd-win64-lgpl-shared-8.1.zip' '0098a4e9d21d84b2fe73c335292f239e980f696ec9c8c481f1a9e6eada57cea2'
$ff = (Get-ChildItem target/native/ff-8.1.4 -Directory -Filter 'ffmpeg-n8.1*' | Select-Object -First 1).FullName
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs -or !$ff) {throw 'Missing x64 C++ compiler or FFmpeg SDK'}
$env:ADO_VCVARS = Join-Path $vs 'VC/Auxiliary/Build/vcvars64.bat'
$env:ADO_FF = $ff
$env:ADO_STAGE = (Resolve-Path $Stage).Path
cmd.exe /d /c 'call "%ADO_VCVARS%" && cl /nologo /std:c++17 /O2 /MT /EHsc /LD /I"%ADO_FF%\include" native\video.cpp /Fo:target\native\video.obj /link /libpath:"%ADO_FF%\lib" avformat.lib avcodec.lib avutil.lib avfilter.lib /OUT:"%ADO_STAGE%\ado-video.dll" /IMPLIB:target\native\ado-video.lib'
if ($LASTEXITCODE) {throw 'Native renderer compilation failed'}
Copy-Item "$ff/bin/*.dll",target/native/mpv/libmpv-2.dll -Destination $Stage
Copy-Item target/native/mpv/LICENSE.LGPL -Destination "$Stage/LICENSE-mpv.LGPL"
Copy-Item "$ff/LICENSE*" -Destination $Stage

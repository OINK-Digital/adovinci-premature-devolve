# User-local, CPU-only transcription. No PATH changes or administrator rights.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Join-Path $env:LOCALAPPDATA 'AdoVinci\Speech'
$install = Join-Path $root 'whisper-1.9.2'
$stage = Join-Path $root ("download-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage -Force | Out-Null
function Get-VerifiedSpeechFile([string] $Url, [string] $Output, [string] $Expected) {
    if (!(Test-Path -LiteralPath $Output)) {
        $partial = Join-Path $stage ([guid]::NewGuid().ToString('N') + '.part')
        Invoke-WebRequest -Uri $Url -OutFile $partial -UseBasicParsing
        if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $Expected) { throw "Checksum failed for $Url" }
        Move-Item -LiteralPath $partial -Destination $Output
    }
    if ((Get-FileHash -LiteralPath $Output -Algorithm SHA256).Hash -ne $Expected) { throw "Unexpected content at $Output" }
}
$archive = Join-Path $root 'whisper-1.9.2-x64.zip'
Get-VerifiedSpeechFile 'https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-bin-x64.zip' $archive '49dcc16de826f20bd53d44f947a1ae49dfa81f86cad67a64d80820cb192d674a'
if (!(Test-Path -LiteralPath $install)) {
    $extract = Join-Path $stage 'bin'
    Expand-Archive -LiteralPath $archive -DestinationPath $extract
    $cli = Get-ChildItem -LiteralPath $extract -Filter 'whisper-cli.exe' -File -Recurse | Select-Object -First 1
    if (!$cli) { throw 'whisper-cli.exe missing from release archive' }
    Move-Item -LiteralPath $cli.Directory.FullName -Destination $install
}
if (!(Test-Path -LiteralPath (Join-Path $install 'whisper-cli.exe'))) { throw "Missing executable in $install" }
$model = Join-Path $root 'ggml-base.en.bin'
Get-VerifiedSpeechFile 'https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin' $model 'a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002'
if (!(Get-ChildItem -LiteralPath $stage -Force)) { Remove-Item -LiteralPath $stage }
Write-Output "Installed local English speech recognition at $root"

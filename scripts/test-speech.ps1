# Backend regression using synthetic speech. No microphone or playback.
$ErrorActionPreference='Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
if (Test-Path "$HOME\.cargo\bin\cargo.exe") { $env:Path = "$HOME\.cargo\bin;$env:Path" }
Add-Type -AssemblyName System.Speech
$previous=$env:ADOVINCI_SPEECH_FIXTURE
$wav=Join-Path $env:TEMP ("adovinci-narration-" + [guid]::NewGuid().ToString('N') + '.wav')
try {
    $voice=New-Object System.Speech.Synthesis.SpeechSynthesizer
    try {
        $voice.SetOutputToWaveFile($wav)
        $voice.Rate=-1
        $voice.Speak('We left home before sunrise. The mountain climb was difficult. By the river, we stopped to set up camp.')
    } finally { $voice.Dispose() }
    $env:ADOVINCI_SPEECH_FIXTURE=$wav
    cargo test --locked --lib local_narration -- --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Narration regression failed' }
} finally {
    $env:ADOVINCI_SPEECH_FIXTURE=$previous
    if (Test-Path -LiteralPath $wav) { Remove-Item -LiteralPath $wav }
}

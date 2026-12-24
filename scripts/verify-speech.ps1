# PowerShell 7. Offline tests on the public speech fixtures listed in docs/QA.md.
# No GUI, system input, recording device, cloud API, or automatic download.
[CmdletBinding()]
param(
    [string] $Fixtures,
    [string] $CudaLibraries,
    [switch] $IncludeBase,
    [ValidateRange(1, 80)] [int] $Repeat = 1
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Fixtures) { $Fixtures = Join-Path $root 'logs/fixtures' }
$dir = (Resolve-Path -LiteralPath $Fixtures).Path
$device = if ($CudaLibraries) { 'CUDA' } else { 'CPU' }
$worker = Join-Path $root 'src-tauri/binaries/voxtake-gpu-cuda.exe'
if ($CudaLibraries) {
    $CudaLibraries = (Resolve-Path -LiteralPath $CudaLibraries).Path
    if (!(Test-Path -LiteralPath $worker -PathType Leaf)) { throw "Missing $worker" }
}
$models = [ordered]@{
    'small-q5_1' = 'AE85E4A935D7A567BD102FE55AFC16BB595BDB618E11B2FC7591BC08120411BB'
}
if ($IncludeBase) {
    $models['base-q5_1'] = '422F1AE452ADE6F30A004D7E5C6A43195E4433BC370BF23FAC9CC591F01A8898'
}
foreach ($model in $models.Keys) {
    $path = Join-Path $dir "ggml-$model.bin"
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $models[$model]) {
        throw "Unexpected model SHA-256 for $path"
    }
}
foreach ($fixture in @('speech.wav','script.txt','uk-1.wav','uk-2.wav','uk-3.wav','uk-1.txt','uk-2.txt','uk-3.txt')) {
    if (!(Test-Path -LiteralPath (Join-Path $dir $fixture) -PathType Leaf)) { throw "Missing $fixture" }
}
$results = Join-Path $root "logs/speech-$device-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $results | Out-Null
Write-Host "Test logs: $results"
function Invoke-VoxTakeFixture {
    param([string] $Case, [string] $Label)
    $log = Join-Path $results "$Label.log"
    cargo test --offline --locked --lib "e2e::$Case" -- --exact --ignored --nocapture *> $log
    $code = $LASTEXITCODE
    $report = [IO.File]::ReadAllText($log)
    if ($code -ne 0 -or $report -notmatch 'test result: ok\. 1 passed; 0 failed') {
        throw "Failed $Label. See $log"
    }
    $summary = [regex]::Matches($report,'(?m)^(Overall alignment:|covered |final.wav word accuracy|\d+ phrases,|final\.(wav|srt):).*?$')
    Write-Host "Passed $Label"
    foreach ($item in $summary) { Write-Host "  $($item.Value.Trim())" }
    return $report
}
$keys = @('VOXTAKE_HOME','VOXTAKE_MODELS','VOXTAKE_QA_DIR','VOXTAKE_QA_WORKER','VOXTAKE_QA_GPU_LIBS',
    'VOXTAKE_QA_PROJECT','VOXTAKE_QA_MODEL','VOXTAKE_QA_SERIES','VOXTAKE_QA_STYLE','VOXTAKE_QA_REPEAT',
    'VOXTAKE_MODEL','VOXTAKE_LANGUAGE','VOXTAKE_TEXT','VOXTAKE_MP3','VOXTAKE_STRICT',
    'VOXTAKE_DOWNLOAD','VOXTAKE_TRACE','VOXTAKE_REQUIRE_FULL')
$old = @{}
foreach ($key in $keys) { $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process') ?? [NullString]::Value }
Push-Location -LiteralPath (Join-Path $root 'src-tauri')
try {
    # PowerShell can coerce $null to an empty string in .NET method calls.
    # A missing variable and a defined, empty one differ for Rust's var_os.
    foreach ($key in $keys) { [Environment]::SetEnvironmentVariable($key, [NullString]::Value, 'Process') }
    $env:VOXTAKE_HOME = Join-Path $results 'test-profile'
    $env:VOXTAKE_QA_DIR = $dir
    $env:VOXTAKE_MODELS = $dir
    $env:VOXTAKE_MP3 = Join-Path $dir 'speech.wav'
    $env:VOXTAKE_TEXT = Join-Path $dir 'script.txt'
    $env:VOXTAKE_REQUIRE_FULL = '1'
    $env:VOXTAKE_TRACE = '1'
    if ($CudaLibraries) {
        $env:VOXTAKE_QA_WORKER = $worker
        $env:VOXTAKE_QA_GPU_LIBS = $CudaLibraries
    }
    foreach ($model in $models.Keys) {
        $env:VOXTAKE_MODEL = Join-Path $dir "ggml-$model.bin"
        $env:VOXTAKE_QA_MODEL = $model
        $env:VOXTAKE_LANGUAGE = 'en'
        $env:VOXTAKE_STRICT = $null
        $env:VOXTAKE_QA_SERIES = $null
        $null = Invoke-VoxTakeFixture 'english_take_edges' "$model-en-edges"
        $series = @('en')
        if ($model -eq 'small-q5_1') {
            $null = Invoke-VoxTakeFixture 'ukrainian_readings' "$model-uk-words"
            $null = Invoke-VoxTakeFixture 'ukrainian_take_edges' "$model-uk-edges"
            $series += 'uk'
        }
        foreach ($lang in $series) {
            $label = "$model-$lang"
            $env:VOXTAKE_LANGUAGE = $lang
            if ($lang -eq 'uk') {
                $env:VOXTAKE_STRICT = '1'
                $env:VOXTAKE_QA_SERIES = 'uk'
            }
            $report = Invoke-VoxTakeFixture 'e2e_session' "$label-session"
            if ($report -notmatch "model on $device" -or $report -notmatch 'covered 3/3, rollbacks 0' -or
                [regex]::Matches($report,'(?m)^take ph ').Count -ne 3) {
                throw "Check the device, coverage, or extra takes in $label-session.log"
            }
            $project = [regex]::Match($report,'(?m)^project kept at (.+)$').Groups[1].Value.Trim()
            if (!$project) { throw 'No saved test project.' }
            $env:VOXTAKE_QA_PROJECT = (Resolve-Path -LiteralPath $project).Path
            $null = Invoke-VoxTakeFixture 'saved_speech_edges' "$label-signal"
            $env:VOXTAKE_QA_REPEAT = if ($lang -eq 'uk') { [string]$Repeat } else { '1' }
            $null = Invoke-VoxTakeFixture 'export_saved_session' "$label-repeat"
        }
    }
} finally {
    Pop-Location
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process') }
}

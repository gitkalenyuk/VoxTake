# Verify locally built Windows deliverables without opening the GUI or installer.
# Supply -Fixtures to exercise the Rust profile test on two isolated copies.
# Leave the small logs and test projects. Use -KeepProfileCopies for debugging.
[CmdletBinding()]
param(
    [string] $OutputDir,
    [string] $Fixtures,
    [switch] $KeepProfileCopies
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -LiteralPath (Join-Path $root 'package.json') -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a numeric release version.' }
if (!$OutputDir) { $OutputDir = Join-Path $root 'release' }
$output = (Resolve-Path -LiteralPath $OutputDir).Path
$base = "VoxTake-$version-portable-win64"
$dir = Join-Path $output $base
$zipfile = "$dir.zip"
$installer = "VoxTake_$($version)_x64-setup.exe"
$setup = Join-Path $output $installer
$target = Join-Path $root 'src-tauri/target/release'
function Assert-VoxTakeWindowsImage {
    param([string] $File, [int[]] $Machine, [int] $Subsystem)
    $stream = [IO.File]::OpenRead($File)
    $reader = [IO.BinaryReader]::new($stream)
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Invalid MZ header in $File" }
        $stream.Position = 60
        $pe = $reader.ReadUInt32()
        $stream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x4550) { throw "Invalid PE header in $File" }
        if ($reader.ReadUInt16() -notin $Machine) { throw "Unexpected target architecture in $File" }
        $stream.Position = $pe + 24 + 68
        if ($reader.ReadUInt16() -ne $Subsystem) { throw "Unexpected Windows subsystem in $File" }
    } finally { $reader.Dispose() }
}
$app = Join-Path $dir 'VoxTake.exe'
Assert-VoxTakeWindowsImage -File $app -Machine 0x8664 -Subsystem 2
Assert-VoxTakeWindowsImage -File (Join-Path $dir 'binaries/voxtake-gpu-cuda.exe') -Machine 0x8664 -Subsystem 3
# The NSIS bootstrap itself may be x86. Its application payload must be x64.
Assert-VoxTakeWindowsImage -File $setup -Machine @(0x014c,0x8664) -Subsystem 2
foreach ($file in @($setup, $app)) {
    if ((Get-Item -LiteralPath $file).VersionInfo.ProductVersion -ne $version) {
        throw "Expected product version $version in $file"
    }
}
$checksums = Get-Content -LiteralPath (Join-Path $output "VoxTake-$version-SHA256SUMS.txt")
$computed = foreach ($path in @($setup, $zipfile)) {
    $sha = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    "$sha  $(Split-Path -Leaf $path)"
}
if (Compare-Object @($checksums) @($computed) -CaseSensitive) { throw 'Release checksums differ' }
if ((Get-FileHash -LiteralPath $setup).Hash -ne (Get-FileHash -LiteralPath (Join-Path $target "bundle/nsis/$installer")).Hash) {
    throw 'The packaged installer differs from the NSIS build.'
}

$files = [ordered]@{
    'VoxTake.exe' = (Join-Path $target 'voxtake.exe')
    'binaries/voxtake-gpu-cuda.exe' = (Join-Path $root 'src-tauri/binaries/voxtake-gpu-cuda.exe')
    'LICENSE' = (Join-Path $root 'LICENSE')
    'THIRD_PARTY.txt' = (Join-Path $root 'THIRD_PARTY.txt')
    'README.md' = (Join-Path $root 'docs/portable-ua.md')
    'VoxTake.portable' = (Join-Path $dir 'VoxTake.portable')
}
$model = 'data/models/ggml-small-q5_1.bin'
$hasModel = Test-Path -LiteralPath (Join-Path $dir $model) -PathType Leaf
if ($hasModel) {
    $files[$model] = Join-Path $dir $model
    if ((Get-FileHash -LiteralPath $files[$model]).Hash -ne 'AE85E4A935D7A567BD102FE55AFC16BB595BDB618E11B2FC7591BC08120411BB') {
        throw 'Model differs from the pinned whisper.cpp collection.'
    }
}
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($zipfile)
try {
    $expected = $files.Keys | ForEach-Object { "$base/$_" }
    if (Compare-Object -ReferenceObject $expected -DifferenceObject @($archive.Entries.FullName) -CaseSensitive) {
        throw 'The ZIP contains unexpected files or is incomplete.'
    }
    foreach ($rel in $files.Keys) {
        $entry = $archive.GetEntry("$base/$rel")
        $source = (Get-FileHash -LiteralPath $files[$rel]).Hash
        $unpacked = (Get-FileHash -LiteralPath (Join-Path $dir $rel)).Hash
        $stream = $entry.Open()
        try { $zipped = (Get-FileHash -InputStream $stream).Hash }
        finally { $stream.Dispose() }
        if ($source -ne $zipped -or $source -ne $unpacked) { throw "Different SHA-256 for $rel" }
    }
} finally { $archive.Dispose() }
Write-Output "Verified both deliverables and $($files.Count) portable files for v$version."
if (!$Fixtures) { return }
if (!$hasModel) { throw 'Profile testing requires the portable build with Small Q5.' }
$fixturesDir = (Resolve-Path -LiteralPath $Fixtures).Path
foreach ($fixture in @('uk-1.wav', 'uk-1.txt')) {
    if (!(Test-Path -LiteralPath (Join-Path $fixturesDir $fixture) -PathType Leaf)) { throw "Missing $fixture" }
}
$workspace = Join-Path $root "logs/portable-check-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $workspace -Force | Out-Null
[IO.Compression.ZipFile]::ExtractToDirectory($zipfile, $workspace)
$profile = Join-Path $workspace $base
New-Item -ItemType File -Path (Join-Path $profile 'voxtake-qa-only') | Out-Null

$old = @{}
foreach ($key in @('VOXTAKE_QA_DIR','VOXTAKE_HOME','VOXTAKE_MODELS','VOXTAKE_QA_MOVED')) {
    $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process') ?? [NullString]::Value
}
Push-Location -LiteralPath (Join-Path $root 'src-tauri')
try {
    $env:VOXTAKE_QA_DIR = $fixturesDir
    $env:VOXTAKE_MODELS = $null
    $env:VOXTAKE_QA_MOVED = $null
    $env:VOXTAKE_HOME = $null
    # Find the console test harness through Cargo. It must discover the marker
    # beside its own executable without a VOXTAKE_HOME path override.
    $manifest = Join-Path $workspace 'cargo.jsonl'
    $buildLog = Join-Path $workspace 'build.log'
    cargo test --locked --offline --lib --no-run --message-format=json-render-diagnostics > $manifest 2> $buildLog
    if ($LASTEXITCODE -ne 0) { throw "Cannot build test harness. See $buildLog" }
    $harness = @(Get-Content -LiteralPath $manifest | Where-Object { $_ -match '"executable":"[^"]+' } | ForEach-Object {
        $artifact = ConvertFrom-Json -InputObject $_
        if ($artifact.reason -eq 'compiler-artifact' -and $artifact.target.name -eq 'voxtake_lib' -and $artifact.profile.test) {
            $artifact.executable
        }
    })
    if ($harness.Count -ne 1 -or (Split-Path -Leaf $harness[0]) -notmatch '^voxtake_lib-[0-9a-f]+\.exe$') {
        throw "Expected a unique local Rust test executable. See $manifest"
    }
    $testName = 'voxtake-profile-test.exe'
    Copy-Item -LiteralPath $harness[0] -Destination (Join-Path $profile $testName)
    $copy = $profile
    foreach ($step in @('create', 'move')) {
        if ($step -eq 'move') {
            $copy = Join-Path $workspace ("Profile " + [char]0x0407 + " 2")
            Copy-Item -LiteralPath $profile -Destination $copy -Recurse
            $env:VOXTAKE_QA_MOVED = '1'
        }
        $log = Join-Path $workspace "$step.log"
        & (Join-Path $copy $testName) --ignored --exact e2e::portable_profile --nocapture *> $log
        if ($LASTEXITCODE -ne 0 -or !(Select-String -LiteralPath $log -SimpleMatch '1 passed; 0 failed' -Quiet)) {
            throw "Portable profile verification failed. See $log"
        }
        Write-Output "Profile $step passed. Log $log"
    }
    if (!$KeepProfileCopies) {
        # Only remove the four large files we just copied into each scratch
        # profile. Never recurse, follow links, or touch a changed file.
        $sources = @{
            'VoxTake.exe' = $files['VoxTake.exe']
            'binaries/voxtake-gpu-cuda.exe' = $files['binaries/voxtake-gpu-cuda.exe']
        }
        $sources[$model] = $files[$model]
        $sources[$testName] = $harness[0]
        foreach ($folder in @($profile, $copy)) {
            foreach ($rel in $sources.Keys) {
                $candidate = Get-Item -LiteralPath (Join-Path $folder $rel)
                $node = $candidate
                while ($node.FullName -ne $workspace) {
                    if (!$node.FullName.StartsWith("$workspace\", [StringComparison]::OrdinalIgnoreCase) -or
                        ($node.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                        throw 'Unexpected path in temporary profile'
                    }
                    $node = if ($node -is [IO.DirectoryInfo]) { $node.Parent } else { $node.Directory }
                }
                if ((Get-FileHash -LiteralPath $candidate.FullName).Hash -eq (Get-FileHash -LiteralPath $sources[$rel]).Hash) {
                    Remove-Item -LiteralPath $candidate.FullName
                }
            }
        }
    }
} finally {
    Pop-Location
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process') }
}

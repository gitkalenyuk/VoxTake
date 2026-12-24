# Run after "npm run tauri build -- --bundles nsis" in a clean output folder.
[CmdletBinding()]
param(
    [string] $OutputDir,
    [string] $ModelPath
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -LiteralPath (Join-Path $root 'package.json') -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a numeric release version.' }
if (!$OutputDir) { $OutputDir = Join-Path $root 'release' }
$output = (New-Item -ItemType Directory -Force -Path $OutputDir).FullName
$target = Join-Path $root 'src-tauri/target/release'
$installerName = "VoxTake_$($version)_x64-setup.exe"
$installer = Join-Path $target "bundle/nsis/$installerName"
$binary = Join-Path $target 'voxtake.exe'
$worker = Join-Path $root 'src-tauri/binaries/voxtake-gpu-cuda.exe'
$portableName = "VoxTake-$version-portable-win64"
$dir = Join-Path $output $portableName
$archive = "$dir.zip"
$setup = Join-Path $output $installerName
$sums = Join-Path $output "VoxTake-$version-SHA256SUMS.txt"
foreach ($path in @($dir, $archive, $setup, $sums)) {
    if (Test-Path -LiteralPath $path) { throw "Output already exists. Choose a new -OutputDir to protect existing work: $path" }
}
foreach ($source in @($binary, $installer, $worker)) {
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Build the release and its GPU helper first. Missing $source" }
}
if ($ModelPath) {
    $expected = 'AE85E4A935D7A567BD102FE55AFC16BB595BDB618E11B2FC7591BC08120411BB'
    if ((Get-FileHash -LiteralPath $ModelPath -Algorithm SHA256).Hash -ne $expected) {
        throw 'Model mismatch. Use the multilingual ggml-small-q5_1.bin from the pinned whisper.cpp collection.'
    }
}

# Build exclusively from named files. Never package live user settings, projects, drafts or CUDA libraries.
$files = [ordered]@{
    'VoxTake.exe' = $binary
    'binaries/voxtake-gpu-cuda.exe' = $worker
    'LICENSE' = (Join-Path $root 'LICENSE')
    'THIRD_PARTY.txt' = (Join-Path $root 'THIRD_PARTY.txt')
    'README.md' = (Join-Path $root 'docs/portable-ua.md')
}
if ($ModelPath) { $files['data/models/ggml-small-q5_1.bin'] = (Get-Item -LiteralPath $ModelPath).FullName }
New-Item -ItemType Directory -Path $dir | Out-Null
foreach ($entry in $files.GetEnumerator()) {
    $dest = Join-Path $dir $entry.Key
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath $entry.Value -Destination $dest
}
$marker = Join-Path $dir 'VoxTake.portable'
Set-Content -LiteralPath $marker -Encoding ascii -Value 'Keep this file beside VoxTake.exe for a portable profile.'
Copy-Item -LiteralPath $installer -Destination $setup

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($rel in @($files.Keys) + @('VoxTake.portable')) {
        $path = Join-Path $dir $rel
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, $path, "$portableName/$rel", [IO.Compression.CompressionLevel]::Optimal
        ) | Out-Null
    }
} finally { $zip.Dispose() }
$hashes = foreach ($path in @($setup, $archive)) {
    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $path)"
}
Set-Content -LiteralPath $sums -Value $hashes -Encoding ascii
$hashes

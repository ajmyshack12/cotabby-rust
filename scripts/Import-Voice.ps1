# Import an existing approved Windows x64 speech runtime, offline.
# The recognizer is optional. No executable or package setup script runs here.
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)][string]$CotabbyRoot,
    [Parameter(Mandatory)][string]$Destination
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$expected = 'BE2B99EF3619D554C1E8B1110A354A2D3DEB506A04A84C6665B169EBC618F5EF'
$workerHash = '774D550D9CFF523B71BC0C58C1BDDD539F3C50D53AAC6AF13D70CC9022EE2366'

function Assert-VoiceLocalPath([string]$Path, [string]$Inside) {
    if ($Path -notmatch '^[A-Za-z]:[\\/]' -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Path)).DriveType -notin 'Fixed','Removable') {
        throw 'Use a local drive for speech files.'
    }
    $part = $Path
    while ($part) {
        if ([IO.File]::GetAttributes($part) -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Links and reparse points are unsupported. Supply the original local paths.'
        }
        # Walk only inside the selected tree. A workspace may itself be
        # reached through a junction above the selected package directory.
        if (!$Inside -or $part -eq $Inside) { break }
        $part = [IO.Path]::GetDirectoryName($part)
    }
}

function Get-VoiceDirectory([string]$Path) {
    $full = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    Assert-VoiceLocalPath $full
    if (![IO.Directory]::Exists($full)) { throw 'The supplied directory must exist.' }
    return $full
}

# Allowlist files by name, then verify a digest of the complete ordered list
# and its file hashes. Do not copy whole folders, user state or npm scripts.
function Get-VoiceFileList {
    'node.exe'
    'THIRD_PARTY_NOTICES.txt'
    foreach ($file in 'added_tokens.json config.json generation_config.json merges.txt normalizer.json preprocessor_config.json special_tokens_map.json tokenizer_config.json tokenizer.json vocab.json'.Split(' ')) {
        "models/whisper-base/$file"
    }
    'models/whisper-base/onnx/encoder_model_quantized.onnx'
    'models/whisper-base/onnx/decoder_model_merged_quantized.onnx'
    $transformers = 'node_modules/@huggingface/transformers'
    "$transformers/package.json"
    "$transformers/LICENSE"
    "$transformers/dist/transformers.node.mjs"
    $native = 'node_modules/onnxruntime-node'
    "$native/package.json"
    foreach ($name in 'backend binding index version'.Split(' ')) { "$native/dist/$name.js" }
    foreach ($file in 'DirectML.dll dxcompiler.dll dxil.dll onnxruntime.dll onnxruntime_binding.node'.Split(' ')) {
        "$native/bin/napi-v6/win32/x64/$file"
    }
    $common = 'node_modules/onnxruntime-common'
    "$common/package.json"
    foreach ($flavor in 'cjs', 'esm') {
        "$common/dist/$flavor/package.json"
        foreach ($name in 'backend-impl backend env-impl env index inference-session-impl inference-session onnx-model onnx-value tensor-conversion-impl tensor-conversion tensor-factory-impl tensor-factory tensor-impl-type-mapping tensor-impl tensor-utils-impl tensor-utils tensor trace type-helper version'.Split(' ')) {
            "$common/dist/$flavor/$name.js"
        }
    }
    $nested = "$transformers/node_modules"
    foreach ($pkg in 'sharp', '@img/sharp-win32-x64', 'semver') {
        "$nested/$pkg/package.json"
        "$nested/$pkg/LICENSE"
    }
    foreach ($name in 'channel colour composite constructor index input is libvips operation output resize sharp utility'.Split(' ')) {
        "$nested/sharp/dist/$name.mjs"
    }
    foreach ($file in 'index.cjs versions.json lib/libvips-42.dll lib/libvips-cpp-8.18.6.dll lib/sharp-win32-x64-0.35.4.node'.Split(' ')) {
        "$nested/@img/sharp-win32-x64/$file"
    }
    "$nested/semver/index.js"
    foreach ($name in 'comparator index range semver'.Split(' ')) { "$nested/semver/classes/$name.js" }
    foreach ($name in 'clean cmp coerce compare-build compare-loose compare diff eq gt gte inc lt lte major minor neq parse patch prerelease rcompare rsort satisfies sort truncate valid'.Split(' ')) {
        "$nested/semver/functions/$name.js"
    }
    foreach ($name in 'constants debug identifiers lrucache parse-options re'.Split(' ')) {
        "$nested/semver/internal/$name.js"
    }
    foreach ($name in 'gtr intersects ltr max-satisfying min-satisfying min-version outside simplify subset to-comparators valid'.Split(' ')) {
        "$nested/semver/ranges/$name.js"
    }
    foreach ($file in 'color.cjs index.cjs LICENSE.md package.json'.Split(' ')) { "node_modules/@img/colour/$file" }
    foreach ($file in 'package.json LICENSE lib/detect-libc.js lib/elf.js lib/filesystem.js lib/process.js'.Split(' ')) {
        "node_modules/detect-libc/$file"
    }
}

function Get-VoiceDigest([byte[]]$Bytes) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash($Bytes)).Replace('-', '')
    } finally {
        $sha.Dispose()
    }
}

function Get-VoiceManifest([string]$Directory) {
    $lines = [Text.StringBuilder]::new()
    foreach ($item in Get-VoiceFileList) {
        $inputPath = [IO.Path]::Combine($Directory, $item)
        $hash = (Get-FileHash -LiteralPath $inputPath -Algorithm SHA256).Hash
        [void]$lines.Append($hash).Append(' ').Append($item).Append([char]10)
    }
    return $lines.ToString()
}

$root = Get-VoiceDirectory $CotabbyRoot
$dest = Get-VoiceDirectory $Destination
if (($dest.TrimEnd('\') + '\').StartsWith($root.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Choose a destination outside the original Cotabby installation.'
}
$final = [IO.Path]::Combine($dest, 'voice-runtime')
if (Test-Path -LiteralPath $final) {
    throw 'voice-runtime already exists. Keep it or move it aside before importing.'
}
$app = [IO.Path]::Combine($root, 'app')
if (![IO.Directory]::Exists($app)) { $app = $root }
Assert-VoiceLocalPath $app
$sources = @(Get-ChildItem -LiteralPath $app -Directory | Where-Object {
    !($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -and
        [IO.File]::Exists([IO.Path]::Combine($_.FullName, 'node.exe')) -and
        [IO.Directory]::Exists([IO.Path]::Combine($_.FullName, 'models'))
})
if ($sources.Count -ne 1) {
    throw 'Expected one local speech installation under the original Cotabby app folder.'
}
$source = $sources[0].FullName
foreach ($item in Get-VoiceFileList) {
    Assert-VoiceLocalPath ([IO.Path]::Combine($source, $item)) $source
}
$manifest = Get-VoiceManifest $source
if ((Get-VoiceDigest ([Text.Encoding]::ASCII.GetBytes($manifest))) -ne $expected) {
    throw 'The local speech runtime does not match the approved file set.'
}
$worker = [IO.Path]::Combine((Split-Path -Parent $PSScriptRoot), 'voice', 'transcribe.mjs')
Assert-VoiceLocalPath $worker (Split-Path -Parent $PSScriptRoot)
$workerBytes = [Text.Encoding]::UTF8.GetBytes([IO.File]::ReadAllText($worker).Replace([string][char]13 + [char]10, [string][char]10))
if ((Get-VoiceDigest $workerBytes) -ne $workerHash) {
    throw 'Expected the matching transcribe.mjs from this source tree or package.'
}
if (!$PSCmdlet.ShouldProcess($final, 'Import verified local speech files')) { return }

# Build a new sibling directory and publish it only after a second digest check.
# Stream the unnamed file data only. Alternate streams are never imported.
$stage = [IO.Path]::Combine($dest, '.voice-stage-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
try {
    foreach ($item in Get-VoiceFileList) {
        $path = [IO.Path]::Combine($stage, $item)
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
        $inputFile = [IO.File]::OpenRead([IO.Path]::Combine($source, $item))
        try {
            $outputFile = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try { $inputFile.CopyTo($outputFile) } finally { $outputFile.Dispose() }
        } finally { $inputFile.Dispose() }
    }
    if ((Get-VoiceManifest $stage) -cne $manifest) { throw 'Speech runtime copy verification failed.' }
    [IO.File]::WriteAllBytes([IO.Path]::Combine($stage, 'transcribe.mjs'), $workerBytes)
    [IO.File]::WriteAllText([IO.Path]::Combine($stage, 'manifest.sha256'), $manifest, [Text.Encoding]::ASCII)
    [IO.Directory]::Move($stage, $final)
} catch {
    Write-Warning "Import incomplete. Staging folder is inactive: $stage"
    throw
}
Write-Output 'Imported verified speech files. Restart Cotabby Rust, then enable F13 dictation in the tray menu.'

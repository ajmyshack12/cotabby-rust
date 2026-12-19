# Import the optional pinned Windows x64 Qwen pack from an existing local
# installation. The destination is the directory that will hold cotabby-rust.exe.
[CmdletBinding(SupportsShouldProcess)]
param (
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$CotabbyRoot,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][string]$Destination
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Resolve-PackDirectory([string]$Path) {
    $full = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    if ($full -notmatch '^[A-Za-z]:\\' -or
        [IO.DriveInfo]::new([IO.Path]::GetPathRoot($full)).DriveType -eq [IO.DriveType]::Network) {
        throw 'Choose a directory on a local drive.'
    }
    return [IO.Path]::GetFullPath($full)
}

function Assert-PackFile([string]$Path, [string]$Expected) {
    $file = Get-Item -LiteralPath $Path -Force
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular file at $Path"
    }
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw "SHA-256 mismatch for $Path. This pack requires the exact supported build."
    }
}

$source = Resolve-PackDirectory $CotabbyRoot
$destinationDir = Resolve-PackDirectory $Destination
$pack = Join-Path $destinationDir 'qwen'
$native = 'app\runtimes\win-x64\native'
# The AVX-512 CPU DLL differs from the copy in the Vulkan directory.
$pins = [ordered]@{
    "$native\vulkan\ggml-base.dll"   = '7E838BA129672C59AD728F56FC5685CADEFDA56AD50A8FCBCCBB9C851ED90B4A'
    "$native\avx512\ggml-cpu.dll"    = '9BBD41BBDA9904F72194EDCCFFE91068F56E5B6D49D874A556DB08B320E222C7'
    "$native\vulkan\ggml-vulkan.dll" = '515171EFA8556572795EA37F78193EF56D3DD5079D3D221979BE89C107938038'
    "$native\vulkan\ggml.dll"        = '7465A5E0B304255A62FB2E5D01C106CC39FC0F4362BFD99FF99ACB1278CACCCC'
    "$native\vulkan\llama.dll"       = 'E9F3127597085CE9D9A0E49E4BD1F62EFE35624C76F0964E802DC7C60B5156BB'
    'models\Qwen3.5-2B-Base.i1-Q4_K_M.gguf' = 'E3DAA3F6E5ED8DE264FC6E4128713AE1EB0C2649AD69B83F97BFC6A6DDCA3DA8'
}

if ($pack.StartsWith($source.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Choose a destination outside the original installation.'
}
foreach ($relative in $pins.Keys) {
    Assert-PackFile (Join-Path $source $relative) $pins[$relative]
}
if (Test-Path -LiteralPath $pack) {
    $existing = Get-Item -LiteralPath $pack -Force
    if (!$existing.PSIsContainer -or ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        @(Get-ChildItem -LiteralPath $pack -Force).Count -ne $pins.Count) {
        throw "Unexpected existing destination. Left $pack unchanged."
    }
    foreach ($relative in $pins.Keys) {
        Assert-PackFile (Join-Path $pack ([IO.Path]::GetFileName($relative))) $pins[$relative]
    }
    Write-Output "Verified the existing Qwen pack at $pack"
    return
}
if (!$PSCmdlet.ShouldProcess($pack, 'Copy and verify the six local Qwen pack files')) { return }

$stage = Join-Path $destinationDir ('.qwen-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
try {
    foreach ($relative in $pins.Keys) {
        $target = Join-Path $stage ([IO.Path]::GetFileName($relative))
        [IO.File]::Copy((Join-Path $source $relative), $target, $false)
        Assert-PackFile $target $pins[$relative]
    }
    # Rename the verified staging directory on the same volume. Never replace a pack.
    [IO.Directory]::Move($stage, $pack)
}
finally {
    if ([IO.Directory]::Exists($stage)) {
        # Remove only the six known filenames within this invocation's staging folder.
        foreach ($relative in $pins.Keys) {
            $target = Join-Path $stage ([IO.Path]::GetFileName($relative))
            if ([IO.File]::Exists($target)) { Remove-Item -LiteralPath $target -Force }
        }
        [IO.Directory]::Delete($stage, $false)
    }
}
Write-Output "Installed and verified the Qwen pack at $pack"

#requires -Version 7.2
# Build only the committed revision, never the developer working tree or
# locally installed runtimes. The script makes no release or network posts.
[CmdletBinding()]
param([switch]$Offline)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot

function Invoke-Checked([string]$Program,[string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {throw "$Program exited with $LASTEXITCODE"}
}
function Test-App([string]$Directory,[string]$Option,[int]$Expected) {
    $process = Start-Process -FilePath (Join-Path $Directory 'cotabby-rust.exe') -WorkingDirectory $Directory -ArgumentList $Option -WindowStyle Hidden -Wait -PassThru
    if($process.ExitCode -ne $Expected) {throw "Unexpected exit for $Option ($($process.ExitCode))"}
}
function Test-PublicTree([string]$Directory) {
    $pattern = '(?i)[a-z]:[\\/](users|apps|documents and settings|program files|projects)[\\/]|\.cargo[\\/]registry[\\/]src[\\/]|-----BEGIN (?:RSA |OPENSSH |EC )?PRIVATE KEY-----|gh[pousr]_[a-zA-Z0-9]{30,}|github_pat_[a-zA-Z0-9_]{30,}'
    foreach ($item in Get-ChildItem -Force -LiteralPath $Directory -Recurse -File) {
        if ($item.Name -match '(?i)^(settings\.json|original\.json|\.env.*|.*\.(gguf|onnx|pfx|pem|key|dll|pdb|pcm|wav|dmp|log))$') { throw "Forbidden release file $($item.Name)" }
        if($item.Length -gt 10MB){throw "Unreviewed large file $($item.Name)"}
        $bytes=[IO.File]::ReadAllBytes($item.FullName)
        $plain = [Text.Encoding]::ASCII.GetString($bytes)
        if($plain -match $pattern -or ($item.Extension -eq '.exe' -and $plain.Replace([string][char]0,'') -match $pattern)){
            throw "Potential local path or credential in $($item.Name)"
        }
    }
}
$previousFlags=$env:CARGO_ENCODED_RUSTFLAGS
$previousTarget=$env:CARGO_TARGET_DIR
Push-Location $root
try {
    if (git status --porcelain --untracked-files=normal) {throw 'Commit the reviewed files first.'}
    if ($LASTEXITCODE -ne 0){throw 'A Git checkout is required.'}
    $revision=git rev-parse --verify HEAD
    if($revision -notmatch '^[a-f0-9]{40}$'){throw 'Cannot identify source revision.'}
    $version=(Select-String -LiteralPath Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    $label="cotabby-rust-$version"
    $work=Join-Path $root ('target\package-' + [guid]::NewGuid().ToString('N').Substring(0,8))
    $output=Join-Path $root ('dist\' + $revision.Substring(0,12))
    if (Test-Path -LiteralPath $output){throw "Output already exists. Move it aside before building again. $output"}
    $stage=Join-Path $work 'windows'
    $source=Join-Path $work 'source'
    $final=Join-Path $work 'complete'
    $null=New-Item -ItemType Directory -Path $stage,$source,$final
    $srcZip=Join-Path $final "$label-source.zip"
    $appZip=Join-Path $final "$label-windows-x64.zip"
    Invoke-Checked 'git' @('archive','--format=zip',"--output=$srcZip",$revision)
    [IO.Compression.ZipFile]::ExtractToDirectory($srcZip,$source)
    Test-PublicTree $source
    $target='x86_64-pc-windows-msvc'
    $env:CARGO_TARGET_DIR=Join-Path $root 'target\portable'
    $flags=@('-Ctarget-cpu=x86-64','-Clink-arg=/Brepro',"--remap-path-prefix=$env:USERPROFILE=/home/builder")
    $flags+="--remap-path-prefix=$env:USERPROFILE\.cargo=/cargo"
    if($env:CARGO_HOME){$flags+="--remap-path-prefix=$env:CARGO_HOME=/cargo"}
    $flags+="--remap-path-prefix=$root=/project"
    $flags+="--remap-path-prefix=$((git rev-parse --show-toplevel).Replace('/','\'))=/project"
    $env:CARGO_ENCODED_RUSTFLAGS=$flags -join [char]31
    $options=@('--release','--locked','--target',$target)
    if($Offline){$options+='--offline'}
    Push-Location $source
    try{
        Invoke-Checked 'cargo' (@('test')+$options)
        Invoke-Checked 'cargo' (@('build','--bin','cotabby-rust')+$options)
    }finally{Pop-Location}
    $exe=Join-Path $env:CARGO_TARGET_DIR "$target\release\cotabby-rust.exe"
    Copy-Item -LiteralPath $exe -Destination $stage
    $allowed=@('README.md','LICENSE','THIRD_PARTY_LICENSES.md','assets/Gemoji-MIT.txt','assets/Rust-notices.txt',
        'scripts/Import-Qwen.ps1','scripts/Import-Voice.ps1','voice/transcribe.mjs','docs/Qwen.md','docs/Voice.md','docs/Privacy.md','docs/Release.md')
    foreach($name in $allowed){
        $destination=Join-Path $stage $name
        $null=[IO.Directory]::CreateDirectory((Split-Path -Parent $destination))
        Copy-Item -LiteralPath (Join-Path $source $name) -Destination $destination
    }
    $revision | Set-Content -LiteralPath (Join-Path $stage 'REVISION.txt') -Encoding ascii
    Test-PublicTree $stage
    Copy-Item -LiteralPath $srcZip -Destination (Join-Path $stage 'source.zip')
    [IO.Compression.ZipFile]::CreateFromDirectory($stage,$appZip,[IO.Compression.CompressionLevel]::Optimal,$false)
    $check=Join-Path $work 'Extracted Test'
    [IO.Compression.ZipFile]::ExtractToDirectory($appZip,$check)
    $inventory=Get-ChildItem -LiteralPath $check -File -Recurse -Force
    if($inventory.Count -ne $allowed.Count+3){throw 'Unreviewed ZIP contents'}
    foreach ($file in $inventory) {
        $rel=[IO.Path]::GetRelativePath($check,$file.FullName)
        if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath (Join-Path $stage $rel)).Hash) {throw "Extracted bytes changed in $rel"}
    }
    Test-App $check '--self-test' 0
    Test-App $check '--check-qwen' 2
    Test-App $check '--check-voice' 2
    @($appZip,$srcZip) | ForEach-Object {
        (Get-FileHash -LiteralPath $_).Hash.ToLowerInvariant()+'  '+(Split-Path -Leaf $_)
    } | Set-Content -LiteralPath (Join-Path $final 'SHA256SUMS.txt') -Encoding ascii
    $null=[IO.Directory]::CreateDirectory((Split-Path -Parent $output))
    [IO.Directory]::Move($final,$output)
    Write-Output "Verified $output"
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS=$previousFlags
    $env:CARGO_TARGET_DIR=$previousTarget
    Pop-Location
}

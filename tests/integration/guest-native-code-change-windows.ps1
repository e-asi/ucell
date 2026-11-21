param([string]$Clang = $env:UCELL_CLANG)
$ErrorActionPreference = 'Stop'
$priorClang = $env:UCELL_CLANG
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    if ([string]::IsNullOrWhiteSpace($Clang)) { $Clang = 'clang' }
    $env:UCELL_CLANG = (Get-Command $Clang -CommandType Application).Source
    cargo build --locked -p ucellc -p cer-native-upgrade --bins
    if ($LASTEXITCODE -ne 0) { throw 'GuestV1 code_change tools failed to build' }
    $metadata = (cargo metadata --locked --no-deps --format-version 1) | ConvertFrom-Json
    $compiler = Join-Path $metadata.target_directory 'debug/ucellc.exe'
    $test = Join-Path $metadata.target_directory 'debug/guest_code_change.exe'
    $root = Join-Path $metadata.target_directory ('guest code change/' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $root -Force | Out-Null
    $key = Join-Path $root 'development-only.key'
    [IO.File]::WriteAllBytes($key, [byte[]](73) * 32)
    $profiles = @(
        @{ Name = 'sync'; Generate = 'actor-llvm-generate'; Entry = 'Checkpoint'; Source = 'guest-sync' }
        @{ Name = 'hybrid'; Generate = 'actor-hybrid-llvm-generate'; Entry = 'Checkpoint'; Source = 'guest-hybrid' }
        @{ Name = 'async:ReadLater'; Generate = 'actor-async-llvm-generate'; Entry = 'Checkpoint.ReadLater'; Source = 'guest-hybrid' }
    )
    foreach ($profile in $profiles) {
        $directory = Join-Path $root ($profile.Name.Replace(':', '-'))
        New-Item -ItemType Directory -Path $directory | Out-Null
        foreach ($version in @(1, 2)) {
            $source = "examples/cer-native-upgrade/$($profile.Source)-v$version.cer"
            $project = Join-Path $directory "v$version"
            & $compiler $profile.Generate $source $profile.Entry $version $project
            if ($LASTEXITCODE -ne 0) { throw "Generate $($profile.Name) v$version failed" }
            # Reuse dependency artifacts, while keeping each finished DLL with its project.
            $buildTarget = Join-Path $root 'build'
            cargo build --release --manifest-path (Join-Path $project 'Cargo.toml') --target-dir $buildTarget
            if ($LASTEXITCODE -ne 0) { throw "Build $($profile.Name) v$version failed" }
            $manifest = Get-Content (Join-Path $project 'Cargo.toml') -Raw
            $library = [regex]::Match($manifest, '(?m)^name\s*=\s*"([^"]+)"').Groups[1].Value
            $dll = Join-Path $project 'actor.dll'
            Copy-Item -LiteralPath (Join-Path $buildTarget "release/$library.dll") -Destination $dll
            & $compiler actor-arb-sign $source Checkpoint $version $profile.Name $project $dll x86_64-pc-windows-msvc LOCAL-GUEST-TEST $key $version (Join-Path $directory "v$version.arb")
            if ($LASTEXITCODE -ne 0) { throw "Sign $($profile.Name) v$version failed" }
        }
        & $test $profile.Name $directory
        if ($LASTEXITCODE -ne 0) { throw "GuestV1 $($profile.Name) code_change scenario failed" }
    }
}
finally {
    $env:UCELL_CLANG = $priorClang
    Pop-Location
}

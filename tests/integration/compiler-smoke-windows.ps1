$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    # Manual compiler gate. This checks Rust and textual LLVM emission;
    # it does not invoke clang or claim native execution/VM acceptance.
    $packages = @(
        'ucellc', 'ucellc-lexer', 'ucellc-parser', 'ucellc-hir',
        'ucellc-effects', 'ucellc-ownership', 'ucellc-project',
        'ucellc-mir', 'ucellc-llvm', 'ucellc-continuation',
        'ucellc-async-mir', 'ucellc-async-llvm', 'ucellc-native-async',
        'ucellc-actor', 'ucellc-compat', 'ucellc-packager'
    )
    $testArgs = @('test', '--locked', '--no-fail-fast')
    foreach ($package in $packages) { $testArgs += @('-p', $package) }
    & cargo @testArgs
    if ($LASTEXITCODE -ne 0) { throw 'Compiler regression tests failed' }

    & cargo build --locked -p ucellc
    if ($LASTEXITCODE -ne 0) { throw 'Compiler build failed' }

    # cargo locates the executable even when CARGO_TARGET_DIR is configured.
    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate compiler artifacts' }
    $metadata = $metadataJson | ConvertFrom-Json
    $compiler = Join-Path $metadata.target_directory 'debug/ucellc.exe'
    $output = Join-Path $metadata.target_directory 'compiler-smoke'
    New-Item -ItemType Directory -Force -Path $output | Out-Null

    $sources = @(Get-ChildItem examples/tagged-native, examples/mixed-native,
        examples/hello, examples/generic-scalar -Filter '*.cer' -File |
        Sort-Object FullName)
    foreach ($source in $sources) {
        $name = $source.Directory.Name + '-' + $source.BaseName + '.ll'
        & $compiler emit-llvm $source.FullName (Join-Path $output $name)
        if ($LASTEXITCODE -ne 0) { throw "LLVM emission failed: $($source.FullName)" }
    }
    foreach ($project in @('module-project', 'tagged-project', 'mixed-project')) {
        & $compiler emit-project-llvm (Join-Path examples $project) app.main (Join-Path $output "$project.ll")
        if ($LASTEXITCODE -ne 0) { throw "Project LLVM emission failed: $project" }
    }
    Write-Output "Compiler smoke passed: $($sources.Count) sources and 3 module projects; IR in $output"
}
finally {
    Pop-Location
}

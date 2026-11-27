function Copy-CandidateNotices {
    param([string]$Destination, [string]$TargetTriple, [string[]]$Packages)

    $packageArgs = @($Packages | ForEach-Object { '-p'; $_ })
    $tree = cargo tree @packageArgs --target $TargetTriple --edges normal,build --prefix none --format '{p}' --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve Windows candidate dependencies' }
    $registryPackages = @($tree | ForEach-Object {
        if ($_ -match '^(?<name>[-\w]+) v(?<version>[^ ]+)( \(proc-macro\))?( \(\*\))?$') {
            "$($Matches.name)@$($Matches.version)"
        }
    } | Sort-Object -Unique)

    $metadata = cargo metadata --locked --offline --filter-platform $TargetTriple --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read dependency metadata' }
    $dependencies = @((ConvertFrom-Json -InputObject ($metadata -join "`n")).packages | Where-Object {
        $_.source -and "$($_.name)@$($_.version)" -in $registryPackages
    } | Sort-Object name, version)
    if ($dependencies.Count -eq 0 -or $dependencies.Count -ne $registryPackages.Count) {
        throw 'The candidate dependency inventory is incomplete'
    }

    $notices = @('ucell Windows x64 candidate', '', 'ucell workspace Cargo license declaration: MIT OR Apache-2.0', '',
        'Cargo dependencies selected for this Windows build, including build dependencies.',
        'The corresponding upstream license and notice files are in licenses/.', '')
    foreach ($dependency in $dependencies) {
        $name = "$($dependency.name)-$($dependency.version)"
        $source = Split-Path -Parent $dependency.manifest_path
        $target = Join-Path $Destination "licenses/$name"
        New-Item -ItemType Directory -Path $target -Force | Out-Null
        $files = @(Get-ChildItem -LiteralPath $source -File -Recurse | Where-Object {
            $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|COPYRIGHT|UNLICENSE)([._-]|$)'
        })
        if ($dependency.license_file) {
            $files += Get-Item -LiteralPath (Join-Path $source $dependency.license_file)
        }
        if ($files.Count -eq 0) {
            if ($dependency.license) {
                $spdxNote = @("Package: $name", "Declared SPDX license: $($dependency.license)")
                if ($dependency.repository) { $spdxNote += "Repository: $($dependency.repository)" }
                Set-Content -LiteralPath (Join-Path $target 'LICENSE-SPDX.txt') -Value $spdxNote -Encoding UTF8
            } else {
                throw "No license text found for $name"
            }
        }
        foreach ($file in $files | Sort-Object FullName -Unique) {
            $relative = $file.FullName.Substring($source.Length + 1)
            $output = Join-Path $target $relative
            New-Item -ItemType Directory -Path (Split-Path -Parent $output) -Force | Out-Null
            Copy-Item -LiteralPath $file.FullName -Destination $output
        }
        $license = if ($dependency.license) { $dependency.license } else { $dependency.license_file }
        $notices += "$name  $license"
    }

    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Cannot locate Rust toolchain notices' }
    $rustDocs = Join-Path $sysroot 'share/doc/rust'
    $rustTarget = Join-Path $Destination 'licenses/rust-toolchain'
    New-Item -ItemType Directory -Path $rustTarget | Out-Null
    Copy-Item -LiteralPath (Join-Path $rustDocs 'COPYRIGHT-library.html') -Destination $rustTarget
    Copy-Item -LiteralPath (Join-Path $rustDocs 'licenses') -Destination $rustTarget -Recurse
    $notices += '', 'Rust standard library notices: licenses/rust-toolchain/COPYRIGHT-library.html'
    Set-Content -LiteralPath (Join-Path $Destination 'THIRD-PARTY-NOTICES.txt') -Value $notices -Encoding UTF8
}

param([Parameter(Mandatory=$true)][int]$TargetProcessId,[Parameter(Mandatory=$true)][string]$NativeDirectory)
$ErrorActionPreference='Stop'
$sampleProcess=[Diagnostics.Process]::GetProcessById($TargetProcessId)
try {
    $sampleProcess.Refresh()
    $loadedNative=@($sampleProcess.Modules | Where-Object { $_.FileName.StartsWith($NativeDirectory,[StringComparison]::OrdinalIgnoreCase) })
    $nativeModules=@($loadedNative | ForEach-Object { $_.FileName })
    $nativeModuleMappings=@($loadedNative | ForEach-Object { [pscustomobject]@{path=$_.FileName;base=$_.BaseAddress.ToInt64();bytes=$_.ModuleMemorySize} })
    [pscustomobject]@{
        pid=$sampleProcess.Id
        startedUtc=$sampleProcess.StartTime.ToUniversalTime().ToString('o')
        privateBytes=$sampleProcess.PrivateMemorySize64
        workingSetBytes=$sampleProcess.WorkingSet64
        handles=$sampleProcess.HandleCount
        threads=$sampleProcess.Threads.Count
        nativeModules=$nativeModules
        nativeModuleMappings=$nativeModuleMappings
    } | ConvertTo-Json -Compress
} finally { $sampleProcess.Dispose() }

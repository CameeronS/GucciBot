# Windows PowerShell's first command lookup analyses every module ahead of its own on the module path, and the runner
# image's (AWSPowerShell above all) take it 20 to 60 seconds. It saves that only about 13 seconds after a lookup, so the
# tests' short commands end first and each pays it again. Looking a command up here and waiting for the save makes
# theirs take a moment. See issue #105.
$cache = if ($env:PSModuleAnalysisCachePath) { $env:PSModuleAnalysisCachePath }
         else { "$env:LOCALAPPDATA\Microsoft\Windows\PowerShell\ModuleAnalysisCache" }
$started = [DateTime]::Now
Write-Output warm | Out-Null
$looked = [DateTime]::Now
$file = [IO.FileInfo]$cache
while (-not ($file.Exists -and $file.LastWriteTime -gt $looked) -and ([DateTime]::Now - $looked).TotalSeconds -lt 60) {
    Start-Sleep 1
    $file.Refresh()
}
$saved = if ($file.Exists) { "$($file.Length) bytes" } else { "nothing" }
"Lookup took $([int]($looked - $started).TotalSeconds) s, then $([int]([DateTime]::Now - $looked).TotalSeconds) s until the cache saved $saved."

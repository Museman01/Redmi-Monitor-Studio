param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [ValidateRange(5,120)][int]$SampleSeconds=60,
    [ValidateRange(1,30)][int]$SettleSeconds=5,
    [ValidateSet('normal','adaptive')][string]$MemoryTarget='adaptive',
    [ValidateRange(0,86400)][int]$SoakSeconds=0,
    [ValidateRange(5,300)][int]$SoakInterval=60,
    [string]$Output="native-performance.json"
)
$ErrorActionPreference='Stop'
$exePath=(Resolve-Path $Exe).Path
$outputPath=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
$samplePath="$outputPath.jsonl"
$outputDir=Split-Path -Parent $outputPath
if($outputDir){New-Item -ItemType Directory -Force -Path $outputDir|Out-Null}
if ([IO.Path]::GetExtension($exePath) -ne '.exe') { throw 'Expected a desktop EXE' }
# Refuse to measure a second instance. Never stop existing user processes.
$name=[IO.Path]::GetFileNameWithoutExtension($exePath)
if (Get-Process -Name $name -ErrorAction SilentlyContinue) { throw 'Close the existing desktop process before measurement.' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RmsMeasureWindow {
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
 [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd,int command);
}
'@
$profile=Join-Path ([IO.Path]::GetTempPath()) ("rms-measure-"+[guid]::NewGuid().ToString('N'))
$oldProfile=[Environment]::GetEnvironmentVariable('WEBVIEW2_USER_DATA_FOLDER','Process')
$oldTarget=[Environment]::GetEnvironmentVariable('RMS_MEASURE_MEMORY_TARGET','Process')
New-Item -ItemType Directory -Path $profile | Out-Null
$targetTrace=Join-Path $profile 'rms-memory-target.txt'
$readyTrace=Join-Path $profile 'rms-ui-ready.txt'
$root=$null
$hwnd=[IntPtr]::Zero
$logical=[Environment]::ProcessorCount
$report=[ordered]@{
 schema=3; status='incomplete'; memoryTargetMode=$MemoryTarget; executable=[IO.Path]::GetFileName($exePath)
 sha256=(Get-FileHash $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
 os=[Environment]::OSVersion.VersionString; logicalProcessors=$logical
 sampleSeconds=$SampleSeconds; settleSeconds=$SettleSeconds
 startupVisibleMs=$null; startupRenderReadyObservedMs=$null; navigationRenderReadyMs=$null; restoreVisibleMs=$null
 executableBytes=(Get-Item -LiteralPath $exePath).Length
 phases=@(); soak=@(); soakSeconds=$SoakSeconds; soakSummary=@(); error=$null
}
$soakSamples=[System.Collections.Generic.List[object]]::new()
function Write-Sample([string]$Kind,$Data){
    [ordered]@{kind=$Kind;utc=[DateTime]::UtcNow.ToString('o');data=$Data}|ConvertTo-Json -Depth 8 -Compress|Add-Content -LiteralPath $samplePath -Encoding utf8
}
function Get-SoakSummary {
    foreach($hiddenValue in @($false,$true)){
        $rows=@($soakSamples|Where-Object{$_.hidden -eq $hiddenValue -and $_.memoryTargetVerified -and $_.unreadable -eq 0 -and $_.webviewProcesses -gt 0})
        if($rows.Count -eq 0){continue}
        $summary=[ordered]@{hidden=$hiddenValue;samples=$rows.Count;firstElapsedSeconds=$rows[0].elapsedSeconds;lastElapsedSeconds=$rows[-1].elapsedSeconds}
        foreach($metric in @('privateMiB','workingSetMiB','handles','threads','processes')){
            $range=$rows|Measure-Object -Property $metric -Minimum -Maximum
            $summary[$metric]=[ordered]@{first=$rows[0][$metric];last=$rows[-1][$metric];min=$range.Minimum;max=$range.Maximum;delta=[Math]::Round(($rows[-1][$metric]-$rows[0][$metric]),2)}
        }
        $summary
    }
}
function Get-TreeSample([int]$RootId) {
    $table=@(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,CreationDate)
    $ids=[System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($RootId)
    do {
        $changed=$false
        foreach($row in $table) {
            if($ids.Contains([int]$row.ParentProcessId) -and $ids.Add([int]$row.ProcessId)){$changed=$true}
        }
    } while($changed)
    $entries=@()
    $unreadable=0
    foreach($idValue in $ids) {
        try {
            $p=Get-Process -Id $idValue -ErrorAction Stop
            $entries+= [pscustomobject]@{
                key=("$($p.Id):"+$p.StartTime.ToUniversalTime().Ticks)
                name=$p.ProcessName; cpu=[double]$p.TotalProcessorTime.TotalSeconds
                privateBytes=[long]$p.PrivateMemorySize64; workingBytes=[long]$p.WorkingSet64
                handles=[int]$p.HandleCount; threads=[int]$p.Threads.Count
            }
        }catch{$unreadable++}
    }
    if(-not ($entries | Where-Object {$_.key.StartsWith("$($RootId):")})){throw 'Desktop process exited or was unreadable.'}
    return [pscustomobject]@{at=[Diagnostics.Stopwatch]::GetTimestamp(); entries=$entries; unreadable=$unreadable}
}
function Wait-Visibility([IntPtr]$Handle,[bool]$Visible) {
    $watch=[Diagnostics.Stopwatch]::StartNew()
    while($watch.Elapsed.TotalSeconds -lt 10){
        if([RmsMeasureWindow]::IsWindowVisible($Handle) -eq $Visible){return $watch.ElapsedMilliseconds}
        Start-Sleep -Milliseconds 50
    }
    throw 'Window visibility change timed out.'
}
function Measure-Phase([string]$Phase,[int]$RootId){
    Start-Sleep -Seconds $SettleSeconds
    $a=Get-TreeSample $RootId
    Start-Sleep -Seconds $SampleSeconds
    $b=Get-TreeSample $RootId
    $elapsed=($b.at-$a.at)/[double][Diagnostics.Stopwatch]::Frequency
    $before=@{}; foreach($e in $a.entries){$before[$e.key]=$e}
    $after=@{}; foreach($e in $b.entries){$after[$e.key]=$e}
    $cpu=0.0; $matched=0
    foreach($e in $b.entries){
        if($before.ContainsKey($e.key)){
            $cpu += [Math]::Max(0,$e.cpu-$before[$e.key].cpu);$matched++
        }
    }
    $stable=($matched -eq $a.entries.Count -and $matched -eq $b.entries.Count -and $a.unreadable -eq 0 -and $b.unreadable -eq 0)
    $wv=@($b.entries | Where-Object {$_.name -eq 'msedgewebview2'}).Count
    if($wv -eq 0){throw 'WebView2 descendants not observed; process tree incomplete.'}
    $target=if(Test-Path -LiteralPath $targetTrace){(Get-Content -LiteralPath $targetTrace -Raw).Trim()}else{'unobserved'}
    $expected=if($MemoryTarget -eq 'adaptive' -and $Phase -eq 'hidden'){'low'}else{'normal'}
    return [ordered]@{
        phase=$Phase; memoryTarget=$target; expectedMemoryTarget=$expected; memoryTargetVerified=($target -eq $expected); seconds=[Math]::Round($elapsed,3)
        processes=$b.entries.Count; webviewProcesses=$wv
        privateMiB=[Math]::Round((($b.entries|Measure-Object privateBytes -Sum).Sum/1MB),2)
        workingSetMiB=[Math]::Round((($b.entries|Measure-Object workingBytes -Sum).Sum/1MB),2)
        cpuPercentMachineLowerBound=[Math]::Round(100*$cpu/$elapsed/$logical,4)
        cpuStableProcessSet=$stable; unreadableAtStart=$a.unreadable; unreadableAtEnd=$b.unreadable
        processNames=@($b.entries|Group-Object name|ForEach-Object{[ordered]@{name=$_.Name;count=$_.Count}})
    }
}
try {
    # The requested output path and its sidecar belong to this run.
    Set-Content -LiteralPath $samplePath -Value '' -Encoding utf8
    Write-Sample 'start' ([ordered]@{schema=3;sha256=$report.sha256;memoryTarget=$MemoryTarget;soakSeconds=$SoakSeconds;soakInterval=$SoakInterval})
    [Environment]::SetEnvironmentVariable('WEBVIEW2_USER_DATA_FOLDER',$profile,'Process')
    [Environment]::SetEnvironmentVariable('RMS_MEASURE_MEMORY_TARGET',$MemoryTarget,'Process')
    $watch=[Diagnostics.Stopwatch]::StartNew()
    $root=Start-Process -FilePath $exePath -PassThru
    while($watch.Elapsed.TotalSeconds -lt 30){
        $root.Refresh()
        if($root.HasExited){throw 'Desktop process exited during startup.'}
        $hwnd=$root.MainWindowHandle
        if($hwnd -ne [IntPtr]::Zero -and [RmsMeasureWindow]::IsWindowVisible($hwnd)){break}
        Start-Sleep -Milliseconds 50
    }
    if($hwnd -eq [IntPtr]::Zero -or -not [RmsMeasureWindow]::IsWindowVisible($hwnd)){throw 'Visible main window not found.'}
    $report.startupVisibleMs=$watch.ElapsedMilliseconds
    while($watch.Elapsed.TotalSeconds -lt 30 -and -not (Test-Path -LiteralPath $readyTrace)){
        Start-Sleep -Milliseconds 25
    }
    if(-not (Test-Path -LiteralPath $readyTrace)){throw 'UI ready marker not received.'}
    $report.startupRenderReadyObservedMs=$watch.ElapsedMilliseconds
    $report.navigationRenderReadyMs=[double]::Parse((Get-Content -LiteralPath $readyTrace -Raw).Trim(),[Globalization.CultureInfo]::InvariantCulture)
    $report.phases+= (Measure-Phase 'visible' $root.Id)
    Write-Sample 'phase' $report.phases[-1]
    [void][RmsMeasureWindow]::ShowWindowAsync($hwnd,0)
    [void](Wait-Visibility $hwnd $false)
    $report.phases+= (Measure-Phase 'hidden' $root.Id)
    Write-Sample 'phase' $report.phases[-1]
    [void][RmsMeasureWindow]::ShowWindowAsync($hwnd,9)
    $report.restoreVisibleMs=Wait-Visibility $hwnd $true
    $report.phases+= (Measure-Phase 'restored' $root.Id)
    Write-Sample 'phase' $report.phases[-1]
    if($SoakSeconds -gt 0){
        $soakWatch=[Diagnostics.Stopwatch]::StartNew()
        $hidden=$false
        do{
            $sample=Get-TreeSample $root.Id
            $target=if(Test-Path -LiteralPath $targetTrace){(Get-Content -LiteralPath $targetTrace -Raw).Trim()}else{'unobserved'}
            $expected=if($MemoryTarget -eq 'adaptive' -and $hidden){'low'}else{'normal'}
            $actualHidden=-not [RmsMeasureWindow]::IsWindowVisible($hwnd)
            $record=[ordered]@{
                elapsedSeconds=[Math]::Round($soakWatch.Elapsed.TotalSeconds,2)
                hidden=$hidden; actualHidden=$actualHidden
                memoryTarget=$target; expectedMemoryTarget=$expected
                memoryTargetVerified=($target -eq $expected -and $actualHidden -eq $hidden)
                processes=$sample.entries.Count; unreadable=$sample.unreadable
                webviewProcesses=@($sample.entries|Where-Object{$_.name -eq 'msedgewebview2'}).Count
                privateMiB=[Math]::Round((($sample.entries|Measure-Object privateBytes -Sum).Sum/1MB),2)
                workingSetMiB=[Math]::Round((($sample.entries|Measure-Object workingBytes -Sum).Sum/1MB),2)
                handles=($sample.entries|Measure-Object handles -Sum).Sum
                threads=($sample.entries|Measure-Object threads -Sum).Sum
            }
            $soakSamples.Add($record)
            Write-Sample 'soak' $record
            $remaining=$SoakSeconds-$soakWatch.Elapsed.TotalSeconds
            if($remaining -le 0){break}
            $hidden=-not $hidden
            [void][RmsMeasureWindow]::ShowWindowAsync($hwnd, $(if($hidden){0}else{9}))
            [void](Wait-Visibility $hwnd (-not $hidden))
            Start-Sleep -Seconds ([Math]::Min($SoakInterval,[Math]::Max(1,[Math]::Ceiling($remaining))))
        }while($true)
    }
    if(@($report.phases|Where-Object{-not $_.memoryTargetVerified}).Count -gt 0 -or
       @($soakSamples|Where-Object{-not $_.memoryTargetVerified -or $_.unreadable -gt 0 -or $_.webviewProcesses -eq 0}).Count -gt 0){
        $report.status='incomplete'
        $report.error='Memory target, window visibility or process coverage could not be verified.'
    }else{$report.status='ok'}
}catch{
    $report.error=$_.Exception.Message
    throw
}finally{
    [Environment]::SetEnvironmentVariable('WEBVIEW2_USER_DATA_FOLDER',$oldProfile,'Process')
    [Environment]::SetEnvironmentVariable('RMS_MEASURE_MEMORY_TARGET',$oldTarget,'Process')
    if($null -ne $root){
        try{
            $root.Refresh()
            if(-not $root.HasExited){
                if($hwnd -ne [IntPtr]::Zero){[void][RmsMeasureWindow]::ShowWindowAsync($hwnd,9)}
                [void]$root.CloseMainWindow()
                if(-not $root.WaitForExit(5000)){$root.Kill();[void]$root.WaitForExit(5000)}
            }
        }catch{Write-Warning "Measurement process cleanup: $_"}
    }
    # Only our randomly named profile. No shared WebView2/ADB process termination.
    if(Test-Path -LiteralPath $profile){
        try{Remove-Item -LiteralPath $profile -Recurse -Force -ErrorAction Stop}catch{Write-Warning 'Temporary WebView2 profile still in use.'}
    }
    $report.soak=$soakSamples.ToArray()
    $report.soakSummary=@(Get-SoakSummary)
    $report|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $outputPath -Encoding utf8
    Write-Sample 'finish' ([ordered]@{status=$report.status;error=$report.error;summary=$report.soakSummary})
    Get-Content -LiteralPath $outputPath
}

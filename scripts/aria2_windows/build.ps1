$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$mutex=[Threading.Mutex]::new($false,'Local\Ameow-Agent-HeavyBuild')
try {
 try {$owned=$mutex.WaitOne(600000)}catch [Threading.AbandonedMutexException]{$owned=$true}
 if(!$owned){throw 'build slot busy'}
 [Diagnostics.Process]::GetCurrentProcess().PriorityClass='BelowNormal'
 $linux='/mnt/'+$PSScriptRoot.Substring(0,1).ToLowerInvariant()+$PSScriptRoot.Substring(2).Replace('\','/')
 $env:Path="$env:SystemRoot/System32;$env:SystemRoot"
 wsl.exe -d Ubuntu --cd $linux --exec /usr/bin/nice -n 10 /bin/bash build.sh
 if($LASTEXITCODE){throw "build failed $LASTEXITCODE; see logs"}
}finally{if($owned){$mutex.ReleaseMutex()};$mutex.Dispose()}
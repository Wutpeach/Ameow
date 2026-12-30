#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$SignedDirectory,
    [Parameter(Mandatory)][string]$ReleaseTool,
    [Parameter(Mandatory)][string]$TrustedPublicRoots,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Iscc = "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe",
    [switch]$Fixture,
    [string]$OfflineInputDirectory,
    [switch]$MirrorNoticesForMeasurement
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$utf8 = New-Object Text.UTF8Encoding($false)
if ($MirrorNoticesForMeasurement -and -not $Fixture) { throw 'FIXTURE_MEASUREMENT_ONLY: root notice mirror comparisons require -Fixture.' }
function Assert-PlainPath([string]$Path) {
    if (-not [IO.Path]::IsPathFullyQualified($Path) -or $Path -match '["\r\n]') { throw "Choose an absolute plain path: $Path" }
    $item = [IO.Path]::GetFullPath($Path)
    while ($item) {
        if ((Test-Path -LiteralPath $item) -and ((Get-Item -LiteralPath $item).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Reparse path: $Path" }
        $item = [IO.Path]::GetDirectoryName($item)
    }
}
foreach ($path in @($SignedDirectory, $ReleaseTool, $TrustedPublicRoots, $OutputDirectory, $Iscc)) { Assert-PlainPath $path }
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory; existing delivery assets are never overwritten.' }
if (-not (Test-Path -LiteralPath $Iscc -PathType Leaf)) { throw 'INNO_SETUP_NOT_FOUND: install Inno Setup 6 or supply -Iscc.' }
$roots = Get-Content -LiteralPath $TrustedPublicRoots -Raw | ConvertFrom-Json
$production = Get-Content -LiteralPath (Join-Path $repository 'assets/app-update-trust.json') -Raw | ConvertFrom-Json
$testKey = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a'
if ($Fixture) {
    if ($roots.schema -ne 1 -or @($roots.keys).Count -ne 1 -or $roots.keys[0] -cne $testKey) { throw 'FIXTURE_ROOT_REQUIRED: use only the public RFC fixture root.' }
} else {
    if (@($production.keys).Count -eq 0) { throw 'E_APP_UPDATE_TRUST_NOT_CONFIGURED: no production delivery can be made.' }
    if ($production.keys -ccontains $testKey) { throw 'E_RELEASE_TEST_KEY: fixture roots cannot authorize production delivery.' }
    if (($roots | ConvertTo-Json -Compress) -cne ($production | ConvertTo-Json -Compress)) { throw 'E_RELEASE_TRUST_MISMATCH' }
}
$verification = & $ReleaseTool verify-signed $SignedDirectory $TrustedPublicRoots
if ($LASTEXITCODE -ne 0) { throw 'SIGNED_DELIVERY_REQUIRED: existing release verification rejected the input.' }
$report = ($verification -join "`n") | ConvertFrom-Json
if ($report.fixture -ne [bool]$Fixture -or $report.build.version -cnotmatch '^\d+\.\d+\.\d+$') { throw 'E_RELEASE_BUILD_IDENTITY: signed fixture identity differs from delivery mode.' }
if ($Fixture -and ($report.build.commit -cne ('0' * 40) -or -not $report.build.dirty)) { throw 'FIXTURE_IDENTITY_REQUIRED: synthetic debug fixtures only.' }
$version = $report.build.version
$suffix = if ($Fixture) { 'FIXTURE-NOT-FOR-DISTRIBUTION' } else { 'PUBLIC' }
$fileSuffix = if ($Fixture) { "-$suffix" } else { '' }
if ($MirrorNoticesForMeasurement) { $fileSuffix += '-LICENSE-MEASUREMENT-ONLY' }
$name = if ($Fixture) { 'Ameow B Full Update Validation' } else { 'Ameow' }
$appId = if ($Fixture) { 'Ameow.B.FullUpdate.Validation' } else { 'Ameow.Rust' }
New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
$output = [IO.Path]::GetFullPath($OutputDirectory)
$payload = Join-Path $output 'payload'
New-Item -ItemType Directory -Path $payload | Out-Null
Add-Type -AssemblyName System.IO.Compression
function Record([string]$Path, [string]$Name) {
    [ordered]@{path=$Name;bytes=(Get-Item -LiteralPath $Path).Length;sha256=(Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()}
}
function Check-Record([string]$Path, $Record) {
    $actual = Record $Path $Record.path
    if ($actual.bytes -ne $Record.bytes -or $actual.sha256 -cne $Record.sha256) { throw "Changed verified member: $($Record.path)" }
}
function Write-OfflineLicense([string]$YtArchive, [string]$Path) {
    # Use the locked archive's own terms. The compiler input is not installed as a second file.
    $zip = [IO.Compression.ZipFile]::OpenRead($YtArchive)
    try {
        $entry = $zip.GetEntry('_internal/THIRD_PARTY_LICENSES.txt')
        if (-not $entry) { throw 'Missing Windows third-party notices.' }
        $reader = [IO.StreamReader]::new($entry.Open(), [Text.UTF8Encoding]::new($false, $true))
        try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
    $sections = [regex]::Matches($text, '(?ms)^Microsoft Distributable Code\r?\nNote:[^\n]+\n-{80}\r?\n.*?(?=^-{80}\r?$)')
    if ($sections.Count -ne 1 -or -not $sections[0].Value.Contains('copyrighted by Microsoft Corporation.') -or
        -not $sections[0].Value.Contains('distributors and external end users to agree') -or
        -not $sections[0].Value.TrimEnd().EndsWith('file, or by other licenses as marked.')) {
        throw 'Review changed Microsoft Distributable Code terms in yt-dlp.'
    }
    # Drop the index heading and separators. Let the native viewer wrap each original paragraph.
    $terms = $sections[0].Value.Substring($sections[0].Value.IndexOf('This program is linked')).TrimEnd()
    $terms = $terms -replace '(?<![\r\n])\r?\n(?!\r?\n)', ' '
    [IO.File]::WriteAllText($Path, $terms, [Text.UTF8Encoding]::new($true))
}
function Installer-Source {
    $commit = & git -C $repository rev-parse HEAD
    if ($LASTEXITCODE -ne 0 -or $commit -cnotmatch '^[0-9a-f]{40}$') { throw 'E_INSTALLER_SOURCE: cannot resolve commit.' }
    $tree = & git -C $repository rev-parse 'HEAD^{tree}'
    if ($LASTEXITCODE -ne 0 -or $tree -cnotmatch '^[0-9a-f]{40}$') { throw 'E_INSTALLER_SOURCE: cannot resolve tree.' }
    $status = & git -C $repository status --porcelain
    if ($LASTEXITCODE -ne 0) { throw 'E_INSTALLER_SOURCE: cannot resolve working changes.' }
    [ordered]@{commit=$commit;tree=$tree;dirty=[bool]$status}
}
$portableSource = Join-Path $SignedDirectory $report.portable.path
Check-Record $portableSource $report.portable
$portableName = $report.portable.path
if ([IO.Path]::GetFileName($portableName) -cne $portableName -or $report.update.bytes -ne $report.portable.bytes -or $report.update.sha256 -cne $report.portable.sha256) { throw 'E_RELEASE_PORTABLE_UPDATE_MISMATCH' }
Copy-Item -LiteralPath $portableSource -Destination (Join-Path $output $portableName)
$archive = [IO.Compression.ZipArchive]::new([IO.File]::OpenRead((Join-Path $output $portableName)), [IO.Compression.ZipArchiveMode]::Read)
$lines = @('[Files]')
$versionChecks = @()
$installedMembers = @()
$omittedRootLicenses = @()
try {
    if ($archive.Entries.Count -ne @($report.members).Count) { throw 'ZIP member count changed.' }
    foreach ($member in $report.members) {
        $relative = $member.path
        if ($relative -cnotmatch '^[A-Za-z0-9_./-]+$' -or $relative -match '(^|/)\.\.?(/|$)' -or $relative.StartsWith('/')) { throw 'Invalid verified member path.' }
        $entry = $archive.GetEntry($relative)
        if ($null -eq $entry -or $entry.Length -ne $member.bytes) { throw 'ZIP member changed.' }
        $destination = Join-Path $payload $relative
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($destination)) | Out-Null
        $input = $entry.Open(); $stream = [IO.File]::Open($destination, [IO.FileMode]::CreateNew)
        try { $input.CopyTo($stream) } finally { $stream.Dispose(); $input.Dispose() }
        Check-Record $destination $member
        # The complete update ZIP retains mirrors for the immutable 0.5.2 consumer.
        # Installed launchers verify the signed version slot; a second root notice tree is unnecessary.
        if (($relative -ceq 'LICENSE' -or $relative.StartsWith('licenses/', [StringComparison]::Ordinal)) -and -not $MirrorNoticesForMeasurement) {
            $omittedRootLicenses += $member
            continue
        }
        $installedMembers += $member
        $parent = [IO.Path]::GetDirectoryName($relative).Replace('/', '\')
        # Ownership-checked maintenance owns removal, including post-install update slots.
        $flags = if ($relative -ceq 'state.json' -or $relative.StartsWith('versions/')) { 'onlyifdoesntexist uninsneveruninstall' } else { 'ignoreversion uninsneveruninstall' }
        $lines += 'Source: "' + $destination + '"; DestDir: "{app}' + $(if ($parent) { '\' + $parent }) + '"; Flags: ' + $flags
        $versionPath = $relative.Replace('/', '\')
        $versionChecks += "  if not PlainDestination(ExpandConstant('{app}\$versionPath')) then exit;"
        if ($relative.StartsWith("versions/$version/", [StringComparison]::Ordinal)) {
            $versionChecks += "  if not ExistingFileMatches('$versionPath', '$($member.sha256)') then exit;"
        }
    }
} finally { $archive.Dispose() }
$launcherRecord = @($report.members | Where-Object path -CEQ 'Ameow.exe')
if ($launcherRecord.Count -ne 1) { throw 'Missing stable launcher.' }
$lines += 'Source: "' + (Join-Path $payload 'Ameow.exe') + '"; DestDir: "{tmp}"; DestName: "ameow-setup-maintenance.exe"; Flags: dontcopy'
$lines += 'Source: "' + (Join-Path $payload 'entry.json') + '"; DestDir: "{tmp}"; DestName: "ameow-setup-entry.json"; Flags: dontcopy'
if ($OfflineInputDirectory) {
    Assert-PlainPath $OfflineInputDirectory
    if ($MirrorNoticesForMeasurement -or $output -match '[{}]') { throw 'Invalid offline build path or mode.' }
    $offlineRoot = Join-Path $output "offline/$version"
    $offlineArgs = @((Join-Path $repository 'scripts/stage_offline.py'), 'windows', $OfflineInputDirectory, $offlineRoot, $version)
    if ($Fixture) { $offlineArgs += '--inspect' }
    $staged = & python -I -B @offlineArgs
    if ($LASTEXITCODE) { throw 'Offline staging failed.' }
    $offline = ($staged -join "`n") | ConvertFrom-Json
    if ($offline.inspection -ne [bool]$Fixture) { throw 'Offline input mode mismatch.' }
    $offlineChecks = @('procedure VerifyOffline;', 'var P: String;', 'begin')
    $offlineRemoval = @('procedure RemoveOffline;', 'var P: String;', 'begin')
    foreach ($item in $offline.files) {
        $source = Join-Path $offlineRoot $item.path
        Check-Record $source $item
        $relative = "AmeowOffline\$version\" + $item.path.Replace('/', '\')
        $directory = [IO.Path]::GetDirectoryName($relative)
        $lines += 'Source: "' + $source + '"; DestDir: "{app}\' + $directory + '"; Flags: ignoreversion uninsneveruninstall nocompression'
        $versionChecks += "  if not PlainDestination(ExpandConstant('{app}\$relative')) then exit;"
        $offlineChecks += "  P := ExpandConstant('{app}\$relative');"
        $offlineChecks += "  if not PlainDestination(P) or not FileExists(P) or (CompareText(GetSHA256OfFile(P), '$($item.sha256)') <> 0) then RaiseException(CustomMessage('MaintenanceFailed'));"
        $offlineRemoval += "  P := ExpandConstant('{app}\$relative');"
        $offlineRemoval += "  if PlainDestination(P) and FileExists(P) and (CompareText(GetSHA256OfFile(P), '$($item.sha256)') = 0) then DeleteFile(P);"
    }
    $offlineChecks += 'end;'
    foreach ($relative in @("AmeowOffline\$version\extractor", "AmeowOffline\$version", 'AmeowOffline')) {
        $offlineRemoval += "  P := ExpandConstant('{app}\$relative'); if PlainDestination(P) then RemoveDir(P);"
    }
    $offlineRemoval += 'end;'
}
$include = Join-Path $output 'payload.iss'
[IO.File]::WriteAllLines($include, [string[]]$lines, $utf8)
if (@($report.members | Where-Object path -CEQ "versions/$version/Ameow.exe").Count -ne 1) { throw 'Missing versioned application.' }
if (-not $Fixture) {
    & python -I -B (Join-Path $PSScriptRoot 'aria2_windows/check_app.py') (Join-Path $payload "versions/$version")
    if ($LASTEXITCODE -ne 0) { throw 'E_RELEASE_ARIA2_BUNDLE: expected one pinned archive in the versioned application.' }
}
$versionCheckInclude = Join-Path $output 'version-check.iss'
[IO.File]::WriteAllLines($versionCheckInclude, [string[]](@('function VersionFilesMatch: Boolean;', 'begin', '  Result := False;') + $versionChecks + @('  Result := True;', 'end;')), $utf8)
if ($OfflineInputDirectory) {
    [IO.File]::AppendAllLines($versionCheckInclude, [string[]]($offlineChecks + $offlineRemoval), $utf8)
}
$manifestSource = Join-Path $SignedDirectory 'manifest.json'
$manifestSourceRecord = Record $manifestSource 'manifest.json'
$installerName = "Ameow_${version}_windows_x64_installer$fileSuffix"
if ($OfflineInputDirectory) { $installerName = "Ameow_$($version)_windows_x64_offline_installer$fileSuffix" }
$defines = @("/DPayloadInclude=$include", "/DVersionCheckInclude=$versionCheckInclude", "/DApplicationId=$appId", "/DApplicationName=$name", "/DApplicationVersion=$version", "/DLauncherHash=$($launcherRecord[0].sha256)", "/DDeliveryOutput=$output", "/DInstallerName=$installerName")
if ($OfflineInputDirectory) {
    $licensePath = Join-Path $output 'offline-microsoft.txt'
    Write-OfflineLicense (Join-Path $offlineRoot 'yt-dlp.artifact') $licensePath
    $defines += @('/DOfflineBuild=1', "/DOfflineLicenseFile=$licensePath")
}
if ($Fixture) { $defines += '/DValidationBuild=1' }
$definition = Record (Join-Path $repository 'distribution/ameow.iss') 'distribution/ameow.iss'
$packaging = Record $PSCommandPath 'scripts/package_windows.ps1'
$includeRecord = Record $include 'payload.iss'
$versionCheckRecord = Record $versionCheckInclude 'version-check.iss'
$installerResources = @('assets/brand/ameow.ico', 'distribution/ameow-wizard-large.png', 'distribution/languages/ChineseSimplified.isl', 'distribution/languages/ChineseTraditional.isl') | ForEach-Object { Record (Join-Path $repository $_) $_ }
$compilerMessages = Record (Join-Path (Split-Path -Parent $Iscc) 'Default.isl') 'Default.isl'
$installerSource = Installer-Source
if ($OfflineInputDirectory -and -not $Fixture -and ($installerSource.dirty -or $installerSource.commit -cne $report.build.commit)) {
    throw 'Offline application and release inputs must be from the same clean commit.'
}
& $Iscc /Qp @defines (Join-Path $repository 'distribution/ameow.iss') *> (Join-Path $output 'inno-build.log')
if ($LASTEXITCODE -ne 0) { throw "Inno compilation failed; see $output/inno-build.log" }
Check-Record (Join-Path $repository $definition.path) $definition
Check-Record $PSCommandPath $packaging
Check-Record $include $includeRecord
if ($OfflineInputDirectory) {
    foreach ($item in $offline.files) { Check-Record (Join-Path $offlineRoot $item.path) $item }
}
Check-Record $versionCheckInclude $versionCheckRecord
foreach ($resource in $installerResources) { Check-Record (Join-Path $repository $resource.path) $resource }
Check-Record (Join-Path (Split-Path -Parent $Iscc) 'Default.isl') $compilerMessages
if ((Installer-Source | ConvertTo-Json -Compress) -cne ($installerSource | ConvertTo-Json -Compress)) { throw 'E_INSTALLER_SOURCE_CHANGED: source identity changed during compilation.' }
# Recheck the immutable core and update archive after compilation, not just before staging.
foreach ($member in $report.members) { Check-Record (Join-Path $payload $member.path) $member }
Check-Record (Join-Path $output $portableName) $report.portable
Check-Record $manifestSource $manifestSourceRecord
$verificationAfter = & $ReleaseTool verify-signed $SignedDirectory $TrustedPublicRoots
if ($LASTEXITCODE -ne 0 -or (($verificationAfter -join "`n") | ConvertFrom-Json | ConvertTo-Json -Depth 30 -Compress) -cne ($report | ConvertTo-Json -Depth 30 -Compress)) { throw 'SIGNED_DELIVERY_CHANGED: verification differs after installer compilation.' }
$manifestName = 'ameow-update-windows-x64.json'
Copy-Item -LiteralPath (Join-Path $SignedDirectory 'manifest.json') -Destination (Join-Path $output $manifestName)
[IO.File]::WriteAllText((Join-Path $output 'verified-release.json'), ($report | ConvertTo-Json -Depth 30), $utf8)
$installer = Record (Join-Path $output "$installerName.exe") "$installerName.exe"
$portable = Record (Join-Path $output $portableName) $portableName
$manifest = Record (Join-Path $output $manifestName) $manifestName
$assets = @($installer, $portable, $manifest)
if ($OfflineInputDirectory) { $assets = @($installer) }
foreach ($asset in $assets) { Check-Record (Join-Path $output $asset.path) $asset }
[IO.File]::WriteAllLines((Join-Path $output 'SHA256SUMS.txt'), [string[]]@($assets | ForEach-Object { "$($_.sha256)  $($_.path)" }), $utf8)
$result = [ordered]@{schema=1;mode=$suffix;fixture=[bool]$Fixture;licenseMeasurementOnly=[bool]$MirrorNoticesForMeasurement;productionKeyCreated=$false;build=$report.build;installer=$installer;portable=$portable;update=$portable;manifest=$manifest;assets=$assets;members=$report.members;installedMembers=$installedMembers;omittedRootLicenseMirrors=$omittedRootLicenses;installerSource=$installerSource;installerDefinition=$definition;installerResources=@($installerResources);compilerMessages=$compilerMessages;packaging=$packaging;compiler=(Record $Iscc 'ISCC.exe')}
if ($OfflineInputDirectory) { $result['offline'] = $offline }
[IO.File]::WriteAllText((Join-Path $output 'delivery.json'), ($result | ConvertTo-Json -Depth 30), $utf8)
Write-Output "Windows delivery: $output/delivery.json ($suffix; nothing uploaded)"

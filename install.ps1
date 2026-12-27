#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Destination = $(if ($env:CARGO_HOME) { Join-Path $env:CARGO_HOME 'bin' } else { Join-Path $HOME '.cargo\bin' }),
    [switch]$Sign,
    [switch]$StopRunning
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$root = $PSScriptRoot
$pairing = Join-Path $root 'pairing/java'
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)

function Get-ContainedPath([string]$Base, [string]$Relative) {
    if ([IO.Path]::IsPathRooted($Relative)) { throw 'Install input path must be relative.' }
    $basePath = [IO.Path]::GetFullPath($Base).TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar
    $candidate = [IO.Path]::GetFullPath((Join-Path $basePath $Relative))
    if (!$candidate.StartsWith($basePath, [StringComparison]::OrdinalIgnoreCase)) { throw 'Install input escaped its directory.' }
    return $candidate
}

function Assert-Hash([string]$Path, [string]$Expected) {
    if ($Expected -notmatch '^[0-9A-F]{64}$' -or !(Test-Path -LiteralPath $Path -PathType Leaf) -or (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -cne $Expected) {
        throw "Verified install artifact is missing or mismatched: $([IO.Path]::GetFileName($Path))"
    }
}

function Test-PairingReceiptValid {
    $receiptPath = Join-Path $pairing 'build/runtime-artifacts.json'
    if (!(Test-Path -LiteralPath $receiptPath -PathType Leaf)) { return $false }
    try {
        $receipt = Get-Content -Raw -LiteralPath $receiptPath | ConvertFrom-Json
        if ($receipt.SchemaVersion -ne 1) { return $false }
        $expectedInputs = @('build.ps1', 'dependencies-lock.json', 'vendor-lock.json')
        $expectedInputs += @(Get-ChildItem -LiteralPath (Join-Path $pairing 'src'), (Join-Path $pairing 'desktop') -Recurse -Filter '*.java' | ForEach-Object { [IO.Path]::GetRelativePath($pairing, $_.FullName).Replace('\', '/') })
        if ((@($expectedInputs | Sort-Object) -join "`n") -cne (@($receipt.Inputs.File | Sort-Object) -join "`n")) { return $false }
        foreach ($inputRecord in $receipt.Inputs) {
            Assert-Hash (Get-ContainedPath $pairing $inputRecord.File) $inputRecord.SHA256
        }
        $artifactNames = @('ukey2-runtime.jar', 'ukey2-worker.jar')
        if ((@($receipt.Artifacts.File | Sort-Object) -join ',') -cne ($artifactNames -join ',')) { return $false }
        foreach ($artifact in $receipt.Artifacts) {
            Assert-Hash (Get-ContainedPath (Join-Path $pairing 'build') $artifact.File) $artifact.SHA256
        }
        return $true
    } catch {
        return $false
    }
}

function Test-FileUnlocked([string]$Path) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { return $true }
    try {
        $stream = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
        $stream.Dispose()
        return $true
    } catch {
        return $false
    }
}

# 1. Verify (or rebuild) pinned Java pairing runtime artifacts.
if (!(Test-PairingReceiptValid)) {
    Write-Host -ForegroundColor Yellow 'Pairing runtime artifacts missing or outdated; building pairing/java/build.ps1...'
    & (Join-Path $pairing 'build.ps1')
    if ($LASTEXITCODE -ne 0) { throw "pairing/java/build.ps1 failed with exit code $LASTEXITCODE." }
}

$receiptPath = Join-Path $pairing 'build/runtime-artifacts.json'
$receiptHash = (Get-FileHash -LiteralPath $receiptPath -Algorithm SHA256).Hash
$receipt = Get-Content -Raw -LiteralPath $receiptPath | ConvertFrom-Json
if ($receipt.SchemaVersion -ne 1) { throw 'Build pairing/java/build.ps1 before installing.' }
$expectedInputs = @('build.ps1', 'dependencies-lock.json', 'vendor-lock.json')
$expectedInputs += @(Get-ChildItem -LiteralPath (Join-Path $pairing 'src'), (Join-Path $pairing 'desktop') -Recurse -Filter '*.java' | ForEach-Object { [IO.Path]::GetRelativePath($pairing, $_.FullName).Replace('\', '/') })
if ((@($expectedInputs | Sort-Object) -join "`n") -cne (@($receipt.Inputs.File | Sort-Object) -join "`n")) { throw 'Pairing source inventory changed; rebuild before installing.' }
foreach ($inputRecord in $receipt.Inputs) { Assert-Hash (Get-ContainedPath $pairing $inputRecord.File) $inputRecord.SHA256 }
$artifactNames = @('ukey2-runtime.jar', 'ukey2-worker.jar')
if ((@($receipt.Artifacts.File | Sort-Object) -join ',') -cne ($artifactNames -join ',')) { throw 'Pairing artifact receipt rejected.' }
foreach ($artifact in $receipt.Artifacts) { Assert-Hash (Get-ContainedPath (Join-Path $pairing 'build') $artifact.File) $artifact.SHA256 }

$dependencyLock = Get-Content -Raw -LiteralPath (Join-Path $pairing 'dependencies-lock.json') | ConvertFrom-Json
$runtimeNames = @('protobuf-java-3.25.9.jar', 'guava-33.7.2-android.jar', 'jsr305-3.0.2.jar', 'failureaccess-1.0.3.jar')
foreach ($name in $runtimeNames) {
    $record = @($dependencyLock | Where-Object File -CEQ $name)
    if ($record.Count -ne 1) { throw 'Pinned runtime dependency record missing or duplicated.' }
    Assert-Hash (Join-Path $pairing ('deps/' + $name)) $record[0].SHA256
}
$vendorLock = Get-Content -Raw -LiteralPath (Join-Path $pairing 'vendor-lock.json') | ConvertFrom-Json
foreach ($record in $vendorLock.Files) { Assert-Hash (Get-ContainedPath (Join-Path $pairing 'vendor/google-ukey2') $record.Path) $record.SHA256 }
$licenseLockHash = (Get-FileHash -LiteralPath (Join-Path $pairing 'runtime-licenses-lock.json') -Algorithm SHA256).Hash
$licenseLock = Get-Content -Raw -LiteralPath (Join-Path $pairing 'runtime-licenses-lock.json') | ConvertFrom-Json
if ((@($licenseLock.File | Sort-Object) -join ',') -cne 'jsr305-LICENSE,protobuf-LICENSE') { throw 'Runtime license inventory rejected.' }
foreach ($record in $licenseLock) { Assert-Hash (Get-ContainedPath (Join-Path $pairing 'licenses') $record.File) $record.SHA256 }

# 2. Build release teamy-broker.exe offline & locked.
Push-Location -LiteralPath $root
try {
    Write-Host -ForegroundColor Yellow 'Building release teamy-broker.exe...'
    & cargo build --release --locked --offline
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE." }
    $metadataText = & cargo metadata --offline --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed after build.' }
    $targetDirectory = ($metadataText | ConvertFrom-Json).target_directory
} finally {
    Pop-Location
}
$builtBinary = Join-Path $targetDirectory 'release/teamy-broker.exe'
if (!(Test-Path -LiteralPath $builtBinary -PathType Leaf)) { throw 'Built teamy-broker.exe was not found in release target directory.' }

$stagingDir = Join-Path ([IO.Path]::GetTempPath()) ('teamy-broker-install-' + [Guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
    $stagedBinary = Join-Path $stagingDir 'teamy-broker.exe'
    Copy-Item -LiteralPath $builtBinary -Destination $stagedBinary

    # Optional Authenticode signing through broker before stopping a running daemon.
    if ($Sign) {
        $brokerCommand = Get-Command 'teamy-broker' -ErrorAction SilentlyContinue
        $signerExecutable = if ($brokerCommand) { $brokerCommand.Source } else { $builtBinary }
        Write-Host -ForegroundColor Yellow 'Signing staged teamy-broker.exe via broker...'
        & $signerExecutable sign $stagedBinary --tier app-code-signing --target-app teamy-broker --purpose 'Sign installed teamy-broker binary' --requesting-app teamy-broker-install
        if ($LASTEXITCODE -ne 0) { throw "Authenticode signing of staged teamy-broker.exe failed with exit code $LASTEXITCODE." }
    }

    $copies = [Collections.Generic.List[object]]::new()
    function Add-Copy([string]$Source, [string]$Relative, [string]$Expected) {
        $file = Get-Item -LiteralPath $Source
        if ($file.PSIsContainer) { throw 'Install input must be a file.' }
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        if ($Expected -and $hash -cne $Expected) { throw 'Verified input changed before install.' }
        $copies.Add([pscustomobject]@{ Source = $file.FullName; File = $Relative; SHA256 = $hash; Bytes = $file.Length })
    }

    Add-Copy $stagedBinary 'teamy-broker.exe' $null
    foreach ($artifact in $receipt.Artifacts) { Add-Copy (Join-Path $pairing ('build/' + $artifact.File)) ('pairing/build/' + $artifact.File) $artifact.SHA256 }
    Add-Copy $receiptPath 'pairing/build/runtime-artifacts.json' $receiptHash
    foreach ($name in $runtimeNames) { Add-Copy (Join-Path $pairing ('deps/' + $name)) ('pairing/deps/' + $name) ($dependencyLock | Where-Object File -CEQ $name).SHA256 }
    foreach ($name in @('dependencies-lock.json', 'vendor-lock.json')) { Add-Copy (Join-Path $pairing $name) ('pairing/' + $name) ($receipt.Inputs | Where-Object File -CEQ $name).SHA256 }
    Add-Copy (Join-Path $pairing 'runtime-licenses-lock.json') 'pairing/runtime-licenses-lock.json' $licenseLockHash
    foreach ($name in @('LICENSE', 'NOTICE')) { Add-Copy (Join-Path $pairing ('vendor/google-ukey2/' + $name)) ('pairing/licenses/google-ukey2/' + $name) ($vendorLock.Files | Where-Object Path -CEQ $name).SHA256 }
    foreach ($record in $licenseLock) { Add-Copy (Join-Path $pairing ('licenses/' + $record.File)) ('pairing/licenses/' + $record.File) $record.SHA256 }

    # 3. Ensure target executable is not locked by a running broker process.
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    $targetBinary = Get-ContainedPath $destination 'teamy-broker.exe'
    if (!(Test-FileUnlocked $targetBinary)) {
        if ($StopRunning) {
            Write-Host -ForegroundColor Yellow 'Stopping running teamy-broker cleanly before replacing binary...'
            & $targetBinary stop 2>$null | Out-Null
            $deadline = [DateTime]::UtcNow.AddSeconds(5)
            while (!(Test-FileUnlocked $targetBinary) -and [DateTime]::UtcNow -lt $deadline) {
                Start-Sleep -Milliseconds 150
            }
        }
        if (!(Test-FileUnlocked $targetBinary)) {
            Write-Warning 'Target teamy-broker.exe is currently running or locked.'
            throw "Cannot overwrite locked teamy-broker.exe. Run 'teamy-broker stop' (or re-run .\install.ps1 -StopRunning) and try again."
        }
    }

    # 4. Copy binary + verified pairing/ runtime and verify every SHA-256 after copy.
    foreach ($copy in $copies) {
        $target = Get-ContainedPath $destination $copy.File
        New-Item -ItemType Directory -Path (Split-Path $target) -Force | Out-Null
        Copy-Item -LiteralPath $copy.Source -Destination $target -Force
        Assert-Hash $target $copy.SHA256
    }

    $files = @($copies | ForEach-Object { [ordered]@{ File = $_.File; SHA256 = $_.SHA256; Bytes = $_.Bytes } })
    $manifestPath = Get-ContainedPath $destination 'pairing/install-manifest.json'
    [ordered]@{ SchemaVersion = 1; Files = $files } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding utf8

    Get-FileHash -LiteralPath $targetBinary -Algorithm SHA256
    Write-Output $(if ($Sign) { "Installed signed teamy-broker.exe with verified pairing/ runtime into $destination." } else { "Installed teamy-broker.exe with verified pairing/ runtime into $destination." })
} finally {
    if (Test-Path -LiteralPath $stagingDir) {
        Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

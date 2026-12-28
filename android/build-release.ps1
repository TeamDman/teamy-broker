[CmdletBinding(DefaultParameterSetName = 'Keystore')]
param(
    [Parameter(Mandatory)][string]$SdkRoot,

    [Parameter(ParameterSetName = 'Keystore', Mandatory)][string]$Keystore,
    [Parameter(ParameterSetName = 'Keystore', Mandatory)][string]$SigningAlias,
    [Parameter(ParameterSetName = 'Keystore', Mandatory)][string]$SigningPasswordEnvironment,
    [Parameter(ParameterSetName = 'Keystore', Mandatory)][string]$KeyPasswordEnvironment,
    [Parameter(ParameterSetName = 'Keystore', Mandatory)]
    [Parameter(ParameterSetName = 'Broker')]
    [string]$ExpectedSignerSha256,

    [Parameter(ParameterSetName = 'Broker', Mandatory)][switch]$UseBroker,
    [Parameter(ParameterSetName = 'Broker')][string]$BrokerExecutable,
    [Parameter(ParameterSetName = 'Broker')][string]$TargetApp = 'teamy-broker-android',
    [Parameter(ParameterSetName = 'Broker')][string]$Purpose = 'Sign Teamy Broker Android release APK v0.28',

    [string]$JavaBin = (Split-Path (Get-Command javac -ErrorAction Stop).Source)
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
# Uses an explicitly supplied key or broker-mediated signing. Never generates keys or installs/pairs.
$publicDebug = 'e96d983997281700b9d0ecc674ec11edec96d433c0fa9ddd5c216479f2b738c9'
if ($ExpectedSignerSha256) {
    if ($ExpectedSignerSha256 -notmatch '^[0-9a-fA-F]{64}$' -or $ExpectedSignerSha256.ToLowerInvariant() -eq $publicDebug) {
        throw 'An approved private production signer fingerprint is required.'
    }
} elseif (-not $UseBroker) {
    throw 'An approved private production signer fingerprint is required.'
}
if (-not $UseBroker) {
    if ($SigningPasswordEnvironment -notmatch '^[A-Za-z_][A-Za-z0-9_]*$' -or $KeyPasswordEnvironment -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
        throw 'Password environment variable names are required.'
    }
}

$out = Join-Path $PSScriptRoot 'build/release'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$manifest = Join-Path $out 'AndroidManifest.xml'
$content = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'AndroidManifest.xml'))
$content = $content.Replace('package="dev.teamy.broker.dummy"','package="dev.teamy.broker.release"').Replace('android:debuggable="true"','android:debuggable="false"').Replace('android:name=".PhoneService"','android:name="dev.teamy.broker.dummy.PhoneService"').Replace('android:name=".BrokerActivity"','android:name="dev.teamy.broker.dummy.BrokerActivity"').Replace('Teamy Broker · NO VAULT','Teamy Broker').Replace('android:versionCode="19"','android:versionCode="28"').Replace('android:versionName="0.19"','android:versionName="0.28"')
[xml]$generated = $content
$ns = 'http://schemas.android.com/apk/res/android'
$app = $generated.manifest.application
$hasConnectDeepLink = $false
foreach ($filter in @($app.activity.'intent-filter')) {
    if ($filter.data -and $filter.data.GetAttribute('scheme', $ns) -eq 'teamy-broker-connect') {
        $hasConnectDeepLink = $true
        break
    }
}
if($generated.manifest.package -ne 'dev.teamy.broker.release' -or
   $generated.manifest.GetAttribute('versionCode',$ns) -ne '28' -or
   $generated.manifest.GetAttribute('versionName',$ns) -ne '0.28' -or
   $app.GetAttribute('debuggable',$ns) -ne 'false' -or
   $app.GetAttribute('allowBackup',$ns) -ne 'false' -or
   $app.GetAttribute('fullBackupContent',$ns) -ne 'false' -or
   -not $hasConnectDeepLink) { throw 'Generated release identity/security manifest rejected before signing.' }
[IO.File]::WriteAllText($manifest,$content,[Text.UTF8Encoding]::new($false))
$target = Join-Path $out 'teamy-broker-release.apk'

if ($UseBroker) {
    $unsignedAligned = Join-Path $out 'teamy-broker-unsigned-aligned.apk'
    try {
        & (Join-Path $PSScriptRoot 'build-debug.ps1') -SdkRoot $SdkRoot -JavaBin $JavaBin -ManifestPath $manifest -OutputDirectory $out -UnsignedOnly
        if ($LASTEXITCODE) { throw 'Release unsigned APK build failed.' }
        if (!(Test-Path -LiteralPath $unsignedAligned -PathType Leaf)) { throw 'Unsigned aligned APK was not produced.' }

        $broker = if ($BrokerExecutable) {
            (Resolve-Path -LiteralPath $BrokerExecutable).Path
        } else {
            (Get-Command 'teamy-broker' -ErrorAction Stop).Source
        }
        $signArgs = @(
            'sign-apk', $unsignedAligned,
            '--out', $target,
            '--target-app', $TargetApp,
            '--purpose', $Purpose,
            '--requesting-app', 'teamy-broker-android-release'
        )
        if ($ExpectedSignerSha256) {
            $signArgs += @('--expected-signer-sha256', $ExpectedSignerSha256)
        }
        & $broker @signArgs
        if ($LASTEXITCODE -ne 0) { throw "Broker-mediated APK signing failed with exit code $LASTEXITCODE." }

        $sdk = (Resolve-Path -LiteralPath $SdkRoot).Path
        $tools = Get-ChildItem -LiteralPath (Join-Path $sdk 'build-tools') -Directory |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'lib/apksigner.jar') } |
            Sort-Object { [version]($_.Name -replace '-.*','') } -Descending |
            Select-Object -First 1
        if (!$tools) { throw 'Android build-tools with apksigner.jar are required for release verification.' }
        $certificate = & (Join-Path $JavaBin 'java.exe') '-jar' (Join-Path $tools.FullName 'lib/apksigner.jar') 'verify' '--print-certs' $target
        if ($LASTEXITCODE -ne 0) { throw 'Release certificate verification failed.' }
        $match = $certificate | Select-String 'Signer #1 certificate SHA-256 digest: ([0-9a-fA-F]{64})'
        if (!$match -or $match.Count -ne 1) { throw 'Release signer certificate output rejected.' }
        $actualSha = $match.Matches.Groups[1].Value.ToLowerInvariant()
        if ($actualSha -eq $publicDebug) { throw 'Release APK must never be signed with the public debug key.' }
        if ($ExpectedSignerSha256 -and $actualSha -ne $ExpectedSignerSha256.ToLowerInvariant()) {
            throw 'Release signer does not match the supplied public fingerprint.'
        }
        & (Join-Path $JavaBin 'java.exe') '-jar' (Join-Path $tools.FullName 'lib/apksigner.jar') 'verify' '--verbose' $target
        if ($LASTEXITCODE -ne 0) { throw 'Release APK verification failed.' }
        & (Join-Path $tools.FullName 'aapt2.exe') 'dump' 'permissions' $target
        if ($LASTEXITCODE -ne 0) { throw 'Release APK permission inspection failed.' }
    } finally {
        if (Test-Path -LiteralPath $unsignedAligned -PathType Leaf) {
            Remove-Item -LiteralPath $unsignedAligned -Force -ErrorAction SilentlyContinue
        }
    }
    Get-FileHash -LiteralPath $target -Algorithm SHA256
    Write-Output "Prepared broker-signed release APK: $target"
} else {
    & (Join-Path $PSScriptRoot 'build-debug.ps1') -SdkRoot $SdkRoot -DebugKeystore $Keystore -JavaBin $JavaBin -ManifestPath $manifest -OutputDirectory $out -SigningAlias $SigningAlias -SigningPasswordEnvironment $SigningPasswordEnvironment -KeyPasswordEnvironment $KeyPasswordEnvironment -ExpectedSignerSha256 $ExpectedSignerSha256
    if ($LASTEXITCODE) { throw 'Release build failed.' }
    $source = Join-Path $out 'teamy-broker-DUMMY-ONLY-debug.apk'
    Move-Item -LiteralPath $source -Destination $target -Force
    Get-FileHash -LiteralPath $target -Algorithm SHA256
    Write-Output "Prepared release APK: $target"
}

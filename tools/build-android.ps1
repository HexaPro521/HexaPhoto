# Builds dist\HexaPhoto.apk. Needs the Android SDK and NDK, a JDK and cargo-ndk.
# Signs with your Android debug key; pass -Keystore and -KeyAlias for a store release.
param([string[]]$Abi = @('arm64-v8a', 'armeabi-v7a', 'x86_64'), [string]$Keystore, [string]$KeyAlias, [string]$Out = 'dist\HexaPhoto.apk')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
function Invoke-Step($exe) { & $exe @args; if ($LASTEXITCODE) { throw "$exe failed" } }
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$newest = { param($d) (Get-ChildItem "$sdk\$d" -Directory | Sort-Object { [version]($_.Name -replace '[^\d.]', '' -replace '^(\d+)$', '$1.0') } | Select-Object -Last 1).FullName }
$bt = & $newest 'build-tools'
$jar = "$(& $newest 'platforms')\android.jar"
if (-not $env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME = & $newest 'ndk' }
$java = if ($env:JAVA_HOME) { "$env:JAVA_HOME\bin\" } else { '' }
$work = 'target\apk'
if (Test-Path $work) { Remove-Item $work -Recurse -Force }
New-Item -ItemType Directory -Force "$work\classes", "$work\stage", (Split-Path $Out) | Out-Null

$targets = $Abi | ForEach-Object { '-t'; $_ }
Invoke-Step cargo ndk @targets -P 26 -o "$work\stage\lib" build --profile mobile -p hexaphoto-android
Invoke-Step "$bt\aapt2.exe" compile --dir android\res -o "$work\res.zip"
Invoke-Step "$bt\aapt2.exe" link -o "$work\base.apk" -I $jar --manifest android\AndroidManifest.xml "$work\res.zip"
Invoke-Step "${java}javac.exe" -nowarn --release 11 -classpath $jar -d "$work\classes" android\java\app\hexaphoto\HexaActivity.java
$classes = (Get-ChildItem "$work\classes" -Recurse -Filter *.class).FullName
Invoke-Step "$bt\d8.bat" --release --min-api 26 --lib $jar --output "$work\stage" @classes

# Libraries are stored uncompressed so that Android can load them straight from the APK.
Invoke-Step "${java}jar.exe" --update --no-manifest --no-compress --file "$work\base.apk" -C "$work\stage" .
Invoke-Step "$bt\zipalign.exe" -f -P 16 4 "$work\base.apk" "$work\aligned.apk"
if ($Keystore) { $sign = @('--ks', $Keystore, '--ks-key-alias', $KeyAlias) }
else {
    $debug = "$env:USERPROFILE\.android\debug.keystore"
    if (-not (Test-Path $debug)) { Invoke-Step "${java}keytool.exe" -genkeypair -keystore $debug -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Android Debug,O=Android,C=US' }
    $sign = @('--ks', $debug, '--ks-pass', 'pass:android')
}
Invoke-Step "$bt\apksigner.bat" sign @sign --out $Out "$work\aligned.apk"
"Built $Out ($([math]::Round((Get-Item $Out).Length / 1MB, 1)) MB)"

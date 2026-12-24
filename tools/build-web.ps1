# Builds the website into web\dist. Any static web host can serve that folder.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
function Invoke-Step($exe) { & $exe @args; if ($LASTEXITCODE) { throw "$exe failed" } }
$bind = '.tools\bin\wasm-bindgen.exe'
if (-not (Test-Path $bind)) {
    Invoke-Step rustup target add wasm32-unknown-unknown
    $v = [regex]::Match((Get-Content Cargo.lock -Raw), 'name = "wasm-bindgen"\r?\nversion = "([^"]+)"').Groups[1].Value
    Invoke-Step cargo install wasm-bindgen-cli --version $v --locked --root .tools
}
# The website is public, so keep this computer's folder names out of the program.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo$([char]0x1f)--remap-path-prefix=$PWD=hexaphoto"
Invoke-Step cargo build --profile mobile --target wasm32-unknown-unknown -p hexaphoto-web
New-Item -ItemType Directory -Force web\dist | Out-Null
Invoke-Step $bind target\wasm32-unknown-unknown\mobile\hexaphoto_web.wasm --target no-modules --no-typescript --remove-name-section --remove-producers-section --out-dir web\dist
Copy-Item web\static\* web\dist -Force
# A packed copy of the program, used only when index.html is opened straight from disk.
$raw = [IO.File]::ReadAllBytes("$PWD\web\dist\hexaphoto_web_bg.wasm")
$mem = New-Object IO.MemoryStream
$gz = New-Object IO.Compression.GZipStream($mem, [IO.Compression.CompressionLevel]::Optimal)
$gz.Write($raw, 0, $raw.Length); $gz.Dispose()
[IO.File]::WriteAllText("$PWD\web\dist\offline.js", 'globalThis.hexaOffline="' + [Convert]::ToBase64String($mem.ToArray()) + '";')
"Built web\dist. Open web\dist\index.html to try it."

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
Invoke-Step cargo build --profile mobile --target wasm32-unknown-unknown -p hexaphoto-web
New-Item -ItemType Directory -Force web\dist | Out-Null
Invoke-Step $bind target\wasm32-unknown-unknown\mobile\hexaphoto_web.wasm --target web --no-typescript --remove-name-section --remove-producers-section --out-dir web\dist
Copy-Item web\static\* web\dist -Force
"Built web\dist. Try it with: python -m http.server 8080 -d web\dist"

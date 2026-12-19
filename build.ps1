$ErrorActionPreference = 'Stop'
$previousHome = $env:CARGO_HOME
$env:CARGO_HOME = Join-Path $PSScriptRoot '.cargo-home'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
} finally {
    $env:CARGO_HOME = $previousHome
    Pop-Location
}

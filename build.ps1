$ErrorActionPreference = 'Stop'
$previousHome = $env:CARGO_HOME
$env:CARGO_HOME = Join-Path $PSScriptRoot '.cargo-home'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
    if ((rustc -vV) -match '^host: .*windows-msvc$') { return }
    $loader = Get-ChildItem 'target/release/build/webview2-com-sys*/**/out/x64/WebView2Loader.dll','target/release/build/webview2-com-sys-*/out/x64/WebView2Loader.dll' |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$loader) { throw 'Missing x64 WebView2Loader.dll' }
    Copy-Item -LiteralPath $loader.FullName -Destination 'target/release/WebView2Loader.dll' -Force
} finally {
    $env:CARGO_HOME = $previousHome
    Pop-Location
}

param([string]$ClangDir)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
if ($ClangDir) {
    $env:CC_aarch64_unknown_linux_musl = Join-Path $ClangDir 'clang.exe'
    $env:AR_aarch64_unknown_linux_musl = Join-Path $ClangDir 'llvm-ar.exe'
    $env:CFLAGS_aarch64_unknown_linux_musl = '-ffreestanding'
}
$env:CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER = 'rust-lld'
cargo build --release --locked --target aarch64-unknown-linux-musl
if ($LASTEXITCODE) {throw 'ARM64 build failed'}
Get-FileHash -LiteralPath 'target\aarch64-unknown-linux-musl\release\qingyu'
cargo build --manifest-path standby/Cargo.toml --release --locked --target aarch64-unknown-linux-musl
if ($LASTEXITCODE) {throw 'ARM64 standby build failed'}
Get-FileHash -LiteralPath 'standby\target\aarch64-unknown-linux-musl\release\qy-standby'

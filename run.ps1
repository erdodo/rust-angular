$ErrorActionPreference = 'Stop'
& cargo run --locked --release --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml') -- @args
exit $LASTEXITCODE

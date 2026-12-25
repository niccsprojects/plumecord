param([switch]$Rebuild, [string]$Steps, [string]$Suffix)
$repo = (Resolve-Path "$PSScriptRoot\..\..").Path
$toolchain = (Select-String -Path "$repo\rust-toolchain.toml" -Pattern 'channel\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
$image = "plumecord-linux-check:$toolchain"
if ($Rebuild -or -not (docker image ls -q $image)) {
    docker build -t $image --build-arg "TOOLCHAIN=$toolchain" "$PSScriptRoot"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
if (-not $Steps) {
    $Steps = @(
        'cargo clippy --manifest-path modules/Cargo.toml --target wasm32-unknown-unknown -- -D warnings',
        'cargo xtask module test',
        'cargo xtask sunbird plugins-test'
    ) -join ' && '
}
$cpus = [Math]::Max(1, [int][Math]::Floor([Environment]::ProcessorCount / 2))
docker run --rm `
    --cpus=$cpus `
    --cpu-shares=256 `
    -v "${repo}:/work" `
    -v "plumecord-linux-target${Suffix}:/work/target" `
    -v "plumecord-linux-modules-target${Suffix}:/work/modules/target" `
    -v plumecord-linux-cargo:/usr/local/cargo/registry `
    -e CARGO_TERM_COLOR=never `
    $image bash -c "set -euo pipefail; $Steps"
exit $LASTEXITCODE

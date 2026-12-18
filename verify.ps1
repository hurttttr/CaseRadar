$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Push-Location $PSScriptRoot
try {
    $container = docker run -d --rm -v caseradar-cargo-registry:/usr/local/cargo/registry -w /code rust:1-slim-bookworm sleep 1800
    foreach ($entry in 'Cargo.toml','Cargo.lock','src','static','tests','migrations') {
        docker cp $entry "${container}:/code/"
    }
    docker exec $container cargo test --locked
    docker exec $container cargo build --locked
    $app = 'target/debug/case-monitor'
    $sample = 'tests/fixtures/sample.csv'
    $preview = docker exec $container $app preview demo.sqlite $sample
    $preview
    $id = ($preview[-1] -split ' ')[-1]
    if ($id -notmatch '^[0-9a-f]{64}$') { throw 'Missing preview ID' }
    docker exec $container $app confirm demo.sqlite $sample $id
    $repeat = docker exec $container $app confirm demo.sqlite $sample $id
    $repeat
    if ($repeat[-1] -notmatch '新增 0 条，重复 2 条') { throw 'Duplicate import failed' }
    $result = docker exec $container $app list demo.sqlite '2026-12-18T14:35:00+08:00'
    $result
    if ($result[-1] -notmatch '6\.75 折.*1\.12 元') { throw 'Replay failed' }
} finally {
    if ($container) { docker stop -t 1 $container | Out-Null }
    Pop-Location
}



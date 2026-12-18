$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$key = (Get-Content -LiteralPath (Join-Path $PSScriptRoot '../secrets/steamdt_key.txt') -Raw).Trim()
if ($key -notmatch '^[!-~]{1,512}$') { throw 'Invalid SteamDT key file' }
try {
    docker volume create caseradar-steamdt | Out-Null
    $key | docker run --rm -i -v caseradar-steamdt:/secret rust:1-slim-bookworm sh -ec 'umask 077; cat > /secret/key.new; chown 10001:10001 /secret/key.new; chmod 400 /secret/key.new; mv /secret/key.new /secret/steamdt_key'
} finally {
    Remove-Variable key
}

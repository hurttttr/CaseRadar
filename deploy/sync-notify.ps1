# PowerShell 7.4+. Update only the named notification files on the local volume.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Join-Path $PSScriptRoot '../secrets'
$settings = Get-Content -LiteralPath (Join-Path $root 'notify.json') -Raw | ConvertFrom-Json
if ($null -eq $settings.channels) { throw 'Expected channels in notify.json' }
$names = @('qqbot_credentials.json','qqbot_targets.json','onebot.json','bark_url.txt','telegram.json','smtp.json','webhook.json','notify.json')
docker volume create caseradar-steamdt | Out-Null
foreach ($name in $names) {
    $path = Join-Path $root $name
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { continue }
    if ((Get-Item -LiteralPath $path).Length -gt 65536) { throw 'Notification file too large' }
    Get-Content -LiteralPath $path -Raw -Encoding utf8 | docker run --rm -i -v caseradar-steamdt:/secret rust:1-slim-bookworm sh -ec 'umask 077; cat > /secret/notify.tmp; chown 10001:10001 /secret/notify.tmp; chmod 400 /secret/notify.tmp; mv /secret/notify.tmp "/secret/$1"' sync $name
}
Write-Output 'Notification files synced. Check the channel status in CaseRadar.'

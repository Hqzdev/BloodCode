param([switch]$AgentsProfile,[switch]$QwenProfile,[switch]$TeamProfile)
$ErrorActionPreference='Stop'
$root=if ($TeamProfile) { Join-Path $env:LOCALAPPDATA 'BloodCode-Team-Qwen' }elseif ($QwenProfile) { Join-Path $env:LOCALAPPDATA 'BloodCode-Qwen' }elseif ($AgentsProfile) { Join-Path $env:LOCALAPPDATA 'BloodCode-Agents' }elseif($env:BLOODCODE_PROFILE){$env:BLOODCODE_PROFILE}elseif($env:OPENCODE_NATIVE_PROFILE){$env:OPENCODE_NATIVE_PROFILE}else{Join-Path $env:LOCALAPPDATA 'BloodCode'}
$reg=Join-Path $root 'state\opencode\service.json'
if(-not (Test-Path -LiteralPath $reg)){return}
$service=Get-Content -LiteralPath $reg -Raw | ConvertFrom-Json
$version = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'bloodcode-server.version') -Raw).Trim()
if ($service.url -notmatch '^http://127\.0\.0\.1:\d+$' -or $service.version -ne $version){throw 'Unexpected service'}
$process=Get-Process -Id $service.pid -ErrorAction SilentlyContinue
if (-not $process){return}
if ($process.Path -ne (Join-Path $PSScriptRoot 'bloodcode-server.exe')){throw 'Server belongs to another folder'}
$headers=@{Authorization='Basic '+[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes('opencode:'+$service.password))}
$info=Invoke-RestMethod -Uri "$($service.url)/api/info" -Headers $headers -TimeoutSec 5 -MaximumRedirection 0
if ($info.pid -ne $process.Id -or $info.version -ne $service.version){throw 'Service does not match'}
Invoke-RestMethod -Method Post -Uri "$($service.url)/api/dispose" -Headers $headers -TimeoutSec 5 -MaximumRedirection 0
if(-not $process.WaitForExit(6000)){throw 'Server has not stopped yet'}
Write-Output 'BloodCode stopped.'

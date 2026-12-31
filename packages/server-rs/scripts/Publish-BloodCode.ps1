#requires -Version 7.2
# Run on the Windows release machine against a trusted, clean build directory.
[CmdletBinding(DefaultParameterSetName='Publish')]
param(
    [Parameter(Mandatory)] [string] $Build,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [Parameter(Mandatory, ParameterSetName='Prepare')] [switch] $PrepareOnly,
    [Parameter(Mandatory, ParameterSetName='Publish')] [string] $Notes,
    [Parameter(ParameterSetName='Publish')] [string] $Revision
)
$ErrorActionPreference = 'Stop'
$repo = 'Hqzdev/BloodCode'
$Build = (Resolve-Path -LiteralPath $Build).Path
$dest = [IO.Path]::GetFullPath($OutputDirectory, $PWD.Path)
$null = [IO.Directory]::CreateDirectory($dest)
$files = Get-Content -LiteralPath "$PSScriptRoot/windows-files.txt"
if (Compare-Object -CaseSensitive $files (Get-ChildItem -LiteralPath $Build -Force -Name)) {
    throw 'Use a clean build folder containing exactly the files listed in windows-files.txt.'
}
foreach ($file in Get-ChildItem -LiteralPath $Build -Force) {
    if ($file.PSIsContainer -or $file.LinkType) { throw "Unexpected entry $($file.Name)" }
}
$stamp = (Get-Content -LiteralPath "$Build/bloodcode-server.version" -Raw).Trim()
if ($stamp -cnotmatch '^((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))-native$') { throw 'Invalid version' }
$v = $Matches[1]
$tag = "v$stamp"
if ((& "$Build/bloodcode-server.exe" --version) -cne $stamp) { throw 'Server version mismatch' }
$banner = (& "$Build/BloodCode.exe" --version | Out-String).Trim()
if (!$banner.StartsWith("BloodCode $v ")) { throw 'Desktop version mismatch' }
$key = [Security.Cryptography.CngKey]::Open('Hqzdev.BloodCode.Release.v1')
$rsa = [Security.Cryptography.RSACng]::new($key)
$name = "BloodCode-$stamp-Windows-x64.zip"
$sum = "BloodCode-$stamp-SHA256.txt"
$manifest = 'BloodCode-update.json'
$tmp = Join-Path $dest ([IO.Path]::GetRandomFileName())
try {
    $pinned = [IO.File]::ReadAllBytes((Resolve-Path "$PSScriptRoot/../src/update-key.der").Path)
    if ([Convert]::ToBase64String($pinned) -cne [Convert]::ToBase64String($rsa.ExportRSAPublicKey())) {
        throw 'Signing key does not match the public key pinned in BloodCode'
    }
    $archive = [IO.Compression.ZipFile]::Open($tmp, 'Create')
    try {
        foreach ($file in $files) {
            $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $archive, (Join-Path $Build $file), $file, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $archive.Dispose() }
    $size = (Get-Item -LiteralPath $tmp).Length
    if ($size -gt 300MB) { throw 'Update exceeds the download limit' }
    $sha = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash.ToLowerInvariant()
    $bytes = [Text.Encoding]::UTF8.GetBytes("BloodCode-Windows-x64`n$v`n$size`n$sha`n")
    $sig = $rsa.SignData($bytes, [Security.Cryptography.HashAlgorithmName]::SHA256,
        [Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $record = [ordered]@{version=$v; size=$size; sha256=$sha; signature=[Convert]::ToBase64String($sig)}
    Move-Item -LiteralPath $tmp -Destination "$dest/$name" -Force
    $record | ConvertTo-Json | Set-Content -LiteralPath "$dest/$manifest" -Encoding utf8NoBOM
    "$sha  $name" | Set-Content -LiteralPath "$dest/$sum" -Encoding ascii
} finally {
    $rsa.Dispose()
    $key.Dispose()
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp }
}
Write-Output "Signed $name  $sha"
if ($PrepareOnly) { return }

$Notes = (Resolve-Path -LiteralPath $Notes).Path
if (!$Revision) { $Revision = git -C $PSScriptRoot rev-parse HEAD }
$remote = gh api "repos/$repo/commits/main" --jq .sha
if ($LASTEXITCODE -or $Revision -cnotmatch '^[0-9a-f]{40}$' -or $remote -cne $Revision) { throw 'Push the release commit to main first' }
$latest = gh release view --repo $repo --json tagName --jq .tagName
if ($LASTEXITCODE -or $latest -cnotmatch '^v(\d+\.\d+\.\d+)-native$' -or [version]$v -le [version]$Matches[1]) {
    throw 'Expected a newer version than the latest stable release'
}
$releases = gh release list --repo $repo --limit 100 --json tagName | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Unable to list releases' }
if ($releases.tagName -notcontains $tag) {
    gh release create $tag --repo $repo --target $Revision --draft --title "BloodCode $stamp · Windows x64" --notes-file $Notes
    if ($LASTEXITCODE) { throw 'Creating the draft failed' }
}
function Get-BloodCodeDraft {
    $draft = gh release view $tag --repo $repo --json targetCommitish,isDraft,isPrerelease,assets | ConvertFrom-Json
    if ($LASTEXITCODE -or !$draft.isDraft -or $draft.isPrerelease -or $draft.targetCommitish -cne $Revision) {
        throw 'Draft does not match the release commit'
    }
    return $draft
}
$draft = Get-BloodCodeDraft
$assets = @($manifest, $sum, $name)
foreach ($file in $assets) {
    if ($draft.assets.name -notcontains $file) {
        gh release upload $tag --repo $repo "$dest/$file"
        if ($LASTEXITCODE) { throw "Upload failed for $file" }
    }
}
$draft = Get-BloodCodeDraft
if ($draft.assets.Count -ne $assets.Count) { throw 'Unexpected release assets' }
foreach ($file in $assets) {
    $asset = $draft.assets | Where-Object { $_.name -ceq $file }
    $expected = (Get-FileHash -LiteralPath "$dest/$file").Hash.ToLowerInvariant()
    if ($asset.state -ne 'uploaded' -or $asset.size -ne (Get-Item -LiteralPath "$dest/$file").Length -or $asset.digest -cne "sha256:$expected") {
        throw "Verification failed for $file"
    }
    Write-Output "Verified $file"
}
gh release edit $tag --repo $repo --draft=false --latest
if ($LASTEXITCODE) { throw 'Publishing the draft failed' }

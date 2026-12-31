# Run in PowerShell 7 with a configured MSVC/SDK, Rust, Zig and Ghostty toolchain.
param([Parameter(Mandatory=$true)][string]$Destination,[switch]$ServerOnly)
$ErrorActionPreference='Stop'
$dest=[IO.Path]::GetFullPath($Destination)
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $serverTarget=if($env:OPENCODE_NATIVE_TARGET){$env:OPENCODE_NATIVE_TARGET}elseif($env:CARGO_TARGET_DIR){"$env:CARGO_TARGET_DIR-server"}else{"$PWD\target"}
    cargo build --locked --release --target-dir $serverTarget
    if ($LASTEXITCODE -ne 0) { throw 'Native server compilation failed' }
    Copy-Item -LiteralPath "$serverTarget\release\bloodcode-server.exe" -Destination "$dest\bloodcode-server.exe"
    $version = (& "$dest\bloodcode-server.exe" --version).Trim()
    if ($version -notmatch '^\d+\.\d+\.\d+-native$') { throw 'Invalid BloodCode version' }
    Set-Content -LiteralPath "$dest\bloodcode-server.version" -Value $version -Encoding ascii
    Copy-Item -LiteralPath '..\..\LICENSE' -Destination $dest
    Copy-Item -LiteralPath 'scripts\Stop-BloodCode.ps1','scripts\Start-Agents.cmd','scripts\bloodcode.example.json','scripts\Start-Qwen.cmd','scripts\Start-Team-Qwen.cmd','scripts\qwen.example.json' -Destination $dest
    Copy-Item -LiteralPath 'README.md' -Destination "$dest\DEVELOPMENT.md"
    Copy-Item -LiteralPath 'AGENTS-IMPLEMENTATION.md' -Destination $dest
    if (-not $ServerOnly) {
        Copy-Item -LiteralPath 'scripts\BloodCode.txt' -Destination "$dest\README.txt"
        node scripts/notices.mjs "$dest\SERVER-NOTICES.md"
        if ($LASTEXITCODE -ne 0) { throw "Server notices failed" }
        Set-Location ..\desktop
        Copy-Item -LiteralPath "apps\desktop\assets\fonts\Manrope-OFL.txt" -Destination $dest
        Copy-Item -LiteralPath "apps\desktop\assets\bloodcode\icon.ico" -Destination "$dest\BloodCode.ico"
        $env:OPENCODE_RUST_SERVER='1'
        $env:OPENCODE_RUNE_WINDOW_TITLE='BloodCode'
        $env:OPENCODE_RUNE_BUNDLE_ID='dev.bloodcode.desktop'
        $env:OPENCODE_RUNE_URL_SCHEME='bloodcode'
        $env:OPENCODE_RUNE_BUILD_CHANNEL='local'
        $env:OPENCODE_RUNE_VERSION=$version -replace '-native$',''
        $env:OPENCODE_RUNE_EMBED_PLUGINS='1'
        $env:OPENCODE_RUNE_EMBED_I18N='1'
        $env:OPENCODE_RUNE_TRACK_GIT_HEAD='1'
        node scripts/bloodcode-round.mjs
        if ($LASTEXITCODE -ne 0) { throw "Could not generate BloodCode icons" }
        $motionConfig = node scripts/bloodcode-motion.mjs
        if ($LASTEXITCODE -ne 0) { throw "Could not prepare Rune icon motion" }
        cargo --config "$motionConfig" build --locked --profile release-quick --jobs 18 --package bloodcode-desktop --bin bloodcode-desktop
        if ($LASTEXITCODE -ne 0) { throw 'Desktop compilation failed' }
        $desktopTarget=if($env:CARGO_TARGET_DIR){$env:CARGO_TARGET_DIR}else{"$PWD\target"}
        Copy-Item -LiteralPath "$desktopTarget\release-quick\bloodcode-desktop.exe" -Destination "$dest\BloodCode.exe"
        Copy-Item -LiteralPath 'apps\desktop\assets\bloodcode\app.png' -Destination "$dest\notification-icon.png"
        Copy-Item -LiteralPath 'THIRD_PARTY_NOTICES.md' -Destination $dest
    }
} finally {
    Pop-Location
}

# Builds the release and writes the deliverable dist\kibotos-v<version>.exe,
# named after the workspace version ("0.1.0" -> kibotos-v0.1.exe).
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

# Rust writes the source paths of the dependencies in the .exe (for panic
# messages): leave out the user folder. This adds to .cargo\config.toml.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$remap = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$cargoHome=cargo']"

cargo build --release -p kibotos-app --config $remap
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Ask Cargo where the build went, so CARGO_TARGET_DIR and build.target-dir
# in .cargo\config.toml are respected (the default is .\target).
$metadata = cargo metadata --format-version 1 --no-deps
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$targetDir = (($metadata -join "`n") | ConvertFrom-Json).target_directory

$line = Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
$version = $line.Matches[0].Groups[1].Value -replace '\.0$', ''
New-Item -ItemType Directory -Force dist | Out-Null
$out = "dist\kibotos-v$version.exe"
Copy-Item (Join-Path $targetDir "release\kibotos.exe") $out -Force
$size = (Get-Item $out).Length
"{0}  ({1:N0} bytes)" -f $out, $size

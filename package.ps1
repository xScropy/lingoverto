# Builds the optimised program and the release downloads.
#   dist\Lingoverto   the complete program, ready to run
#   dist\release      the two downloads for a GitHub release
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo build --release -p lingoverto
if ($LASTEXITCODE -ne 0) { exit 1 }
$version = (Select-String -Path app\Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value

$out = 'dist\Lingoverto'
New-Item -ItemType Directory -Force $out, dist\release | Out-Null
Copy-Item target\release\lingoverto.exe "$out\Lingoverto.exe" -Force
Copy-Item LICENSE "$out\LICENSE.txt" -Force
Copy-Item data\dict.db, CREDITS.txt, LICENSE-DICTIONARY.txt -Destination $out -Force
New-Item -ItemType Directory -Force "$out\models" | Out-Null
'enar', 'aren', 'enfr', 'fren' | ForEach-Object { Copy-Item "data\models\$_" -Destination "$out\models" -Recurse -Force }

# The zip holds a "Lingoverto" folder, like the offline packs, so that they merge.
$files = 'Lingoverto.exe', 'LICENSE.txt', 'CREDITS.txt', 'dict.db', 'models', 'LICENSE-DICTIONARY.txt' | ForEach-Object { "Lingoverto/$_" }
Remove-Item dist\release\* -Force
& "$env:SystemRoot\System32\tar.exe" -a -c -f "dist\release\Lingoverto-$version-full.zip" -C dist $files
if ($LASTEXITCODE -ne 0) { exit 1 }
Copy-Item "$out\Lingoverto.exe" dist\release
Get-ChildItem dist\release | ForEach-Object {
    '{0}  {1:N1} MB  {2}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), ($_.Length / 1MB), $_.Name
}
'program {0:N1} MB' -f ((Get-Item "$out\Lingoverto.exe").Length / 1MB)

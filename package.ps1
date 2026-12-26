# Builds the optimised program and the release downloads.
#   dist\Lingoverto   the complete program, ready to run
#   dist\release      the three zip files for a GitHub release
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
Copy-Item data\models -Destination $out -Recurse -Force

# Every zip holds a "Lingoverto" folder, so unpacking two of them in one place merges them.
$program = 'Lingoverto/Lingoverto.exe', 'Lingoverto/LICENSE.txt', 'Lingoverto/CREDITS.txt'
$offline = 'Lingoverto/dict.db', 'Lingoverto/models', 'Lingoverto/LICENSE-DICTIONARY.txt', 'Lingoverto/CREDITS.txt'
$zips = [ordered]@{
    "Lingoverto-$version-full.zip"         = ($program + $offline | Select-Object -Unique)
    "Lingoverto-$version-program-only.zip" = $program
    "Lingoverto-$version-offline-pack.zip" = $offline
}
foreach ($z in $zips.Keys) {
    & "$env:SystemRoot\System32\tar.exe" -a -c -f "dist\release\$z" -C dist $zips[$z]
    if ($LASTEXITCODE -ne 0) { exit 1 }
}
Get-ChildItem dist\release\*.zip | ForEach-Object {
    '{0}  {1:N1} MB  {2}' -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), ($_.Length / 1MB), $_.Name
}
'program {0:N1} MB' -f ((Get-Item "$out\Lingoverto.exe").Length / 1MB)

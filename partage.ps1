# Fabrique « partage\Fantome-Setup.exe » : un seul fichier à donner, qui installe Fantôme sur un autre PC.
# Compilé avec la bibliothèque C intégrée, pour marcher sans les composants Visual C++.
$ErrorActionPreference = 'Stop'
$racine = $PSScriptRoot
$cible = Join-Path $racine 'target\partage'
$sortie = Join-Path $racine 'partage'
Push-Location $racine
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    cargo build --release --offline -p fantome_tap --target-dir $cible
    if ($LASTEXITCODE) { throw 'La compilation du module a échoué.' }
    # Le module est glissé dans l'exe, qui devient l'installateur.
    $env:FANTOME_TAP = "$cible\release\fantome_tap.dll"
    cargo build --release --offline -p fantome --target-dir $cible
    if ($LASTEXITCODE) { throw "La compilation de l'appli a échoué." }
}
finally { Remove-Item Env:RUSTFLAGS, Env:FANTOME_TAP -ErrorAction SilentlyContinue; Pop-Location }

New-Item -ItemType Directory -Force $sortie | Out-Null
Copy-Item "$cible\release\fantome.exe" "$sortie\Fantome-Setup.exe" -Force
Write-Host "Prêt : $sortie\Fantome-Setup.exe"

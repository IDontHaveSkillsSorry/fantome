# Compile Fantôme et prépare le dossier « Fantome-appli », prêt à lancer.
param([switch]$Lancer)
$ErrorActionPreference = 'Stop'
$racine = $PSScriptRoot
$sortie = Join-Path $racine 'Fantome-appli'
Push-Location $racine
try { cargo build --release; if ($LASTEXITCODE) { throw 'La compilation a échoué.' } } finally { Pop-Location }

Get-Process fantome -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$racine*" } | Stop-Process
Start-Sleep -Milliseconds 800
New-Item -ItemType Directory -Force $sortie | Out-Null
Copy-Item "$racine\target\release\fantome.exe" "$sortie\Fantome.exe" -Force

# L'Explorateur garde l'ancien module ouvert : on n'y touche pas. Si le module a changé, il reçoit un nouveau nom,
# et l'appli prend toujours le plus récent.
$dll = "$racine\target\release\fantome_tap.dll"
$dernier = Get-ChildItem $sortie -Filter 'fantome_tap*.dll' | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $dernier -or (Get-FileHash $dernier.FullName).Hash -ne (Get-FileHash $dll).Hash) {
    $neuf = "$sortie\fantome_tap-$(Get-Date -Format 'yyyyMMdd-HHmmss').dll"
    Copy-Item $dll $neuf
    (Get-Item $neuf).LastWriteTime = Get-Date
    $dernier = Get-Item $neuf
}
Get-ChildItem $sortie -Filter 'fantome_tap*.dll' | Where-Object Name -ne $dernier.Name | ForEach-Object { try { Remove-Item $_.FullName -ErrorAction Stop } catch {} }
Write-Host "Prêt : $sortie\Fantome.exe"
if ($Lancer) { Start-Process "$sortie\Fantome.exe" }

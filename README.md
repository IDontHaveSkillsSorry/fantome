<p align="center">
  <img src="docs/banniere.png" alt="Fantôme : ta vraie barre des tâches Windows 11, transparente, avec des widgets dans les vides" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-1.2.2-2d3945" alt="Version 1.2.2">
  <img src="https://img.shields.io/badge/Windows_11-x64-2d3945" alt="Windows 11 x64">
  <img src="https://img.shields.io/badge/Rust-2021-2d3945" alt="Rust 2021">
</p>

Fantôme garde la barre des tâches de Windows 11, la rend transparente et place des widgets dans ses espaces vides : météo, musique, mémoire, carte graphique, processeur, ping et d'autres. Ce n'est pas une barre de remplacement : tes icônes, la recherche et la zone système restent celles de Windows.

L'appli est écrite en Rust et dessinée avec Direct2D. L'installateur tient dans un seul fichier d'environ 2 Mo et ne demande pas de droits administrateur.

![Widgets, réglages et panneaux de Fantôme](docs/apercu.png)

<sub>Capture de la version 1.1. L'onglet « Verrouillage » est arrivé ensuite.</sub>

## Les widgets

| Widget | Ce qu'il montre | Ce qu'il permet |
| --- | --- | --- |
| **Météo** | Temps actuel et prévisions de ta ville | Choisir la ville |
| **Musique** | Le morceau en cours, avec un visualiseur | Lecture, avance, volume à la molette |
| **Mémoire** | RAM utilisée et applis les plus gourmandes | Fermer une appli, après confirmation |
| **Carte graphique** | Température, charge, mémoire vidéo | |
| **Processeur** | Occupation, courbe, nombre de programmes | Ouvrir le Gestionnaire des tâches |
| **Réseau** | Ping | |
| **Mode jeu** | Les applis que tu as choisies | Les fermer, puis les rouvrir d'un clic |
| **Batterie** \* | Niveau, temps restant, secteur | Ouvrir les options d'alimentation |
| **Disques** \* | Place libre de chaque disque | Ouvrir un disque ou le nettoyage |
| **Débit** \* | Réception et envoi en direct | |
| **Son** \* | Volume du PC | Régler, couper, changer de sortie |

\* Éteints au départ : allume-les dans Réglages, Widgets.

## Ce que tu peux régler

Clic droit sur un widget, ou l'engrenage d'un panneau. Tout s'applique en direct.

- **Apparence** : 5 styles de widgets, fond, taille et couleur.
- **Icônes** : 4 familles, 8 dessins par widget, ou ta propre image.
- **Menus** : ouverture au survol ou au clic, fond, coins, taille.
- **Barre Windows** : transparente, floutée ou sombre, masquage automatique, effet au survol.
- **Écran de verrouillage** : tes widgets posés où tu veux sur l'image de Windows + L.
- **Général** : lancement avec Windows, deuxième écran, sauvegarde des réglages.

Le détail de chaque réglage est dans [LISEZ-MOI.md](LISEZ-MOI.md).

## Créer le .exe

### 1. Installer les outils (une seule fois)

Dans PowerShell :

```powershell
winget install Git.Git
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Ferme puis rouvre PowerShell ensuite.

### 2. Récupérer le code

```powershell
git clone https://github.com/IDontHaveSkillsSorry/fantome.git
cd fantome
cargo fetch --locked
```

`cargo fetch` est nécessaire la première fois : l'étape suivante compile hors ligne.

### 3. Fabriquer l'installateur

```powershell
powershell -ExecutionPolicy Bypass -File .\partage.ps1
```

Résultat : **`partage\Fantome-Setup.exe`**, un seul fichier à lancer ou à donner.

### Ou seulement l'appli, sans installateur

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Lancer
```

Résultat : `Fantome-appli\Fantome.exe`, lancé aussitôt. Garde le fichier `fantome_tap-*.dll` à côté : c'est lui qui rend la barre transparente.

## Installer

1. Lance `Fantome-Setup.exe`.
2. Le fichier n'est pas signé. Si Windows affiche « Windows a protégé votre ordinateur », clique sur « Informations complémentaires », puis « Exécuter quand même ».
3. Si Fantôme est déjà là, l'installateur propose de garder tes réglages.

Il faut **Windows 11 sur un PC x64**. Sur Windows 10 ou un PC ARM, la barre ne devient pas transparente.

Pour désinstaller : Paramètres Windows, Applications, Fantôme.

## Comment ça marche

| Dossier | Rôle |
| --- | --- |
| `app/` | L'appli : widgets, panneaux, réglages, installateur |
| `tap/` | Le module (DLL) chargé dans l'Explorateur, qui agit sur la vraie barre |
| `licences/` | Licences des polices |

Le module est chargé dans `explorer.exe` avec `InitializeXamlDiagnosticsEx`, l'interface de diagnostic XAML de Windows. Un antivirus peut s'en méfier. Si l'Explorateur redémarre deux fois en 10 minutes, Fantôme cesse de toucher à la barre jusqu'à son prochain lancement.

## Vie privée

- Réseau : [open-meteo.com](https://open-meteo.com) pour la météo et la recherche de ville, et un ping vers `1.1.1.1`. Rien d'autre.
- Le son est lu pour animer le visualiseur, jamais enregistré.
- Les réglages restent sur ton PC, dans `fantome.json`.

## Crédits

Police [Geist](https://github.com/vercel/geist-font) et icônes [Phosphor](https://phosphoricons.com), dont les licences sont dans [`licences/`](licences).

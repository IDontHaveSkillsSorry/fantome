# Fantôme

Ta vraie barre des tâches Windows, rendue transparente, avec des widgets dans les vides.

- **Installer** : `partage\Fantome-Setup.exe` (voir plus bas)
- **Survoler** : icônes, Rechercher, zone système et horloge s'avancent sous la souris ; un widget survolé ouvre son panneau, qui se referme tout seul (ou au clic, au choix)
- **Musique** : le widget n'apparaît que si quelque chose joue ou si Spotify est ouvert. Boutons, avance et volume sur place, molette pour le volume, clic pour ouvrir le lecteur
- **Mémoire** : survole une appli de la liste, « Fermer », puis confirme. Une appli qui garde une fenêtre ouverte n'est pas forcée ; ce qui reste caché en arrière-plan est arrêté
- **Carte graphique** : température, charge, mémoire vidéo, et occupation du processeur
- **Mode jeu** : coche les applis à fermer, puis rouvre-les d'un clic. Une appli qui garde une fenêtre ouverte n'est jamais forcée.
- **Processeur** : occupation, courbe, nombre de programmes, raccourci vers le Gestionnaire des tâches
- **Batterie** : niveau, temps restant, secteur, économiseur (le widget n'existe que sur un portable)
- **Disques** : place libre de chaque disque ; un clic ouvre le disque, un bouton mène au nettoyage de Windows
- **Débit** : réception et envoi en direct, avec ce qui est passé depuis le lancement
- **Son** : volume du PC (molette sur le widget ou glissière), couper le son, choix de la sortie
- Les cinq derniers sont éteints au départ : allume-les dans Réglages, Widgets.
- **Régler** : clic droit sur un widget, ou l'engrenage d'un panneau. Une fenêtre s'ouvre, tout s'applique en direct :
  - *Apparence* : 5 styles de widgets, fond, taille, couleur (8 pastilles ou la tienne)
  - *Icônes* : 4 familles (ligne, pleine, deux tons, Windows 11), leur couleur, 8 dessins au choix par widget, ou ta propre image (PNG, JPG, ICO…)
  - *Widgets* : allumer, déplacer, changer de côté, vagues de son, ville de la météo
  - *Menus* : panneaux au survol ou au clic, fond (verre, sombre, teinté), coins, taille, glissement
  - *Verrouillage* : tes widgets sur l'écran de verrouillage (Windows + L). Tu les glisses où tu veux sur l'aperçu ; chacun a sa forme (barre, carte, détails = le panneau entier) et sa taille ; fond des cartes verre, sombre ou aucun ; ton fond d'écran ou une image à toi. Windows ne laisse aucune appli dessiner en direct sur cet écran : Fantôme y pose une image, refaite toutes les 10 minutes et au moment de verrouiller.
  - *Barre Windows* : fond de la barre (Windows, transparente, floutée, sombre), plus sombre dès qu'une fenêtre est agrandie (activé au départ), masquer la barre (c'est le réglage de Windows « Masquer automatiquement la barre des tâches » : il reste si on quitte Fantôme ; les widgets sortent et rentrent avec la barre), effet au survol (loupe, icône seule, saut) et sa force
  - *Général* : lancement avec Windows, deuxième écran, enregistrer ou charger ses réglages dans un fichier, quitter
- **Quitter** : Réglages, Général, puis « Quitter Fantôme ». La barre redevient normale.

Le module de la barre reste dans l'Explorateur jusqu'à son redémarrage : une relance ou une mise à jour de Fantôme s'y rebranche au lieu d'en charger un autre. Si Windows le refuse quand même (ancien module d'une version 1.0 ou 1.1.0), les réglages s'ouvrent sur « Barre Windows » avec un bouton pour redémarrer l'Explorateur.

Si l'Explorateur redémarre deux fois en 10 minutes, Fantôme cesse de toucher à la barre Windows jusqu'à son prochain lancement et le note dans le journal.

Réglages dans `fantome.json` à côté de l'appli, images perso dans `icones\`, journal dans `fantome.log`.

Réseau : open-meteo.com (météo et recherche de ville) et un ping vers 1.1.1.1. Rien d'autre.
Le son n'est lu que pour animer le visualiseur, jamais enregistré.

Recompiler : `.\build.ps1 -Lancer`. Vérifier l'affichage sans toucher à la barre : `fantome.exe --apercu <dossier>` dessine chaque widget, panneau et onglet dans des images.

## Donner Fantôme à quelqu'un

`.\partage.ps1` fabrique `partage\Fantome-Setup.exe` : un seul fichier, qui marche sans rien installer d'autre.
- Il installe dans `AppData\Local\Programs\Fantome`, sans droits administrateur, avec un raccourci dans le menu Démarrer (et sur le bureau si on veut).
- Sur un PC qui a déjà Fantôme (installé, ou une copie lancée à la main), il le dit, propose de garder les réglages et d'en mettre une copie dans Documents (`Fantome-reglages-<date>.json`), puis désinstalle l'ancienne version et installe la nouvelle. Si les réglages ne se lisent pas, il s'arrête avant de rien effacer.
- Pour une copie lancée à la main, seuls les fichiers de Fantôme sont retirés ; le reste du dossier ne bouge pas.
- Sur un PC neuf, « Mes réglages… » reprend un fichier de réglages enregistré ailleurs.
- Désinstallation : Paramètres Windows, Applications, Fantôme. Si l'Explorateur garde le module ouvert, il est effacé à la session suivante.
- Il faut Windows 11 sur un PC classique (pas un PC ARM) : ailleurs, la barre ne devient pas transparente.
- Le fichier n'est pas signé : Windows affiche « Windows a protégé votre ordinateur ». Cliquer « Informations complémentaires », puis « Exécuter quand même ».

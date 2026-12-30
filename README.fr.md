# Almanach

[English](README.md) · **Français**

**[Télécharger](https://github.com/DEV-Velris/Almanach/releases/latest)** (dernière version, Windows)

Un tableau de bord local pour ta ferme **Farming Simulator 25**. Un petit mod en lecture seule écrit les données de la ferme dans des fichiers JSON ; une application Windows native les lit et affiche toute la ferme sur un second écran, avec un historique que le jeu ne conserve pas.

- **Tout reste sur ton PC.** Pas de service en ligne, pas de compte Almanach, pas de navigateur intégré. L'application n'accède au réseau que pour chercher une mise à jour (github.com, rien de ta partie n'est envoyé ; désactivable) et, **seulement si tu le demandes**, pour lire la sauvegarde de ton propre serveur de jeu (voir *Sauvegarde d'un serveur* plus bas). Une option, **désactivée par défaut**, partage quelque chose : si tu actives l'affichage Discord, Almanach transmet quelques lignes sur ta partie au Discord de ton PC, et Discord les publie sur ton profil (voir *Discord* plus bas). L'application est un seul exécutable d'environ 23 Mo (egui, Rust) et consomme environ 90 Mo de RAM.
- **Lecture seule.** Le mod ne modifie jamais ta partie. Il observe.
- Interface en **français, anglais et polonais**, avec une page Paramètres (unités, langue, seuils, notifications).
- Développé et testé sur la carte **Le Mechet** en solo, avec Precision Farming, Advanced Damage System, Bank And Credit et un mod litres → tonnes, et essayé aussi sur **Catuaí** (la carte du DLC Beans & Alpacas) et **Kinlaig** (la carte du DLC Highlands Fishing). Toutes les cartes se chargent ; l'écran Carte affiche un fond pour la plupart d'entre elles (voir *Fonds de carte* plus bas).

> Sans lien avec GIANTS Software. *Farming Simulator* est une marque de GIANTS Software.

## Fonctionnement

```
Farming Simulator 25  --mod FS25_Almanach (Lua)-->  fichiers JSON dans
Documents\My Games\FarmingSimulator2025\modSettings\FS25_Almanach\
                                    |
                     Almanach (app Rust) les lit et tient un historique SQLite par sauvegarde
```

Le mod écrit un fichier par sujet (ferme et météo, finances, véhicules, stockage, productions, animaux, champs, marché, contrats, terres, bâtiments, contours des champs, …) et un `status.json` avec les erreurs et le temps pris par chaque section. L'application les relit chaque seconde, ignore un fichier en cours d'écriture, et n'écrit jamais dans le dossier du jeu.

## Fonctionnalités

### Ferme
Argent, prêt, surface et entretien mensuel des bâtiments ; courbe d'argent sur 30 jours (tirée de l'historique propre à l'app) ; une **carte météo détaillée** avec la fin de la pluie en cours, le retour du beau temps, la prochaine averse, une frise de 24 heures et les jours suivants ; les alertes à surveiller, les contrats acceptés et les machines en service (barres de carburant et d'AdBlue, un clic ouvre le véhicule).

![Ferme](docs/screenshots/01-farm.png)

### À faire
Une seule liste des travaux qui attendent sur tes champs, par ordre d'urgence : contrats qui expirent, retourner les cultures flétries, récolte, désherbage, azote, chaux, semis (« sol prêt » ou « à travailler d'abord »), pierres. Les prévisions de pluie s'affichent à côté des récoltes. Filtres, colonnes triables, panneau de détail et bouton pour ouvrir le champ.

![À faire](docs/screenshots/02-todo.png)

### Carte
La carte du jeu avec un fond zoomable et déplaçable et **le vrai contour de chaque champ**. Le panneau latéral fonctionne comme celui du jeu : types de cultures (rangés par catégorie), croissance, composition du sol, points importants (champs, véhicules, bâtiments), terres, **à faire** et, avec Precision Farming, type de sol, pH, azote, rendement et taux de semis. Chaque ligne de légende se coche et se décoche ; un clic sur un objet ouvre sa fiche. Les parcelles que le jeu colore à partir de sa couche de cultures sans les traiter comme des champs (les **plantations de café** de Catuaí) sont dessinées aussi, avec un contour lissé.

![Carte](docs/screenshots/03-map.png)

#### Fonds de carte
L'application n'embarque pas les cartes du jeu. Elle lit l'image de la carte (l'aperçu du PDA en jeu) dans **tes propres fichiers** et garde une copie recadrée dans `%APPDATA%\Almanach\maps` :

- **cartes de base du jeu** (Riverbend Springs, Zielonka, Hutan Pantai) : le fichier `overview.dds` en clair dans le dossier `data\maps` du jeu ;
- **cartes de mods** : l'image d'ensemble dans le zip du mod, lue sans le décompresser ;
- **cartes de DLC officiels** : le DLC est une archive chiffrée que seul le jeu sait ouvrir, l'image ne peut donc pas être lue. **Catuaí** et **Kinlaig** ont une image intégrée à l'exécutable (un recadrage de l'image d'aperçu de la carte que GIANTS a publiée sur le blog de Farming Simulator pour l'extension). Pour tout autre DLC, l'écran Carte affiche un quadrillage avec les contours et les repères, et un message qui dit pourquoi. Tu peux fournir ta propre image : une image carrée déjà recadrée sur le terrain, enregistrée sous `<identifiant de la carte>.custom.png` dans `%APPDATA%\Almanach\maps` (dans l'identifiant, tout caractère autre qu'une lettre, un chiffre, `_` ou `-` devient `_` ; pour Catuaí : `pdlc_beansAndAlpacasPack_beansAndAlpacasMap.custom.png`).

La taille du terrain vient du mod (mod Almanach 1.2 ou plus récent). La lecture des fichiers a été vérifiée en jeu sur une carte de mod (Le Mechet) et une carte de base (Riverbend Springs).

### Champs
Cultures en cours, champs prêts à récolter, pâturages (détectés près des bâtiments d'animaux, ou désignés par toi), mauvaises herbes (d'après les états de herbes du jeu, pas une moyenne), chaux et engrais. Avec **Precision Farming** : azote face à la cible de la culture, pH, type de sol, dernier rendement et taux de semis, affichés seulement une fois le champ analysé (comme dans le jeu).

![Champs](docs/screenshots/05-fields.png)

Tes plantations sans champ (vignes, café…) sont listées avec tes champs et déclenchent les alertes de récolte.

### Véhicules
Tous les véhicules avec carburant, état, heures, valeur et statut. Filtres réparation, carburant, **lavage** et **peinture** ; consommation moyenne mesurée par l'app. Les machines gérées par **Advanced Damage System** montrent leur vrai état et les pannes connues (le jeu y lit 0 dégât).

![Véhicules](docs/screenshots/04-vehicles.png)

### Stockage
Silos, silos-couloirs, balles et palettes, avec la valeur du stock au meilleur prix du moment, le meilleur acheteur, la tendance et une courbe d'historique par produit. Prévient quand un silo est presque plein, et quand un silo-couloir a **fini de fermenter et peut être ouvert**.

![Stockage](docs/screenshots/06-storage.png)

### Productions
Chaque site et chaque chaîne : en marche, arrêtée faute d'entrée ou sortie pleine, stocks d'entrée et de sortie, **combien de temps tient le stock**, et une **marge estimée à l'heure** aux meilleurs prix de vente du moment. Un site peut être exclu des alertes.

### Animaux
Santé, productivité, nourriture et paille par bâtiment, avec **« tient N jours »** mesuré sur l'historique de l'app. Les bâtiments que tu n'utilises pas pour des animaux peuvent être ignorés.

![Animaux](docs/screenshots/08-animals.png)

### Marché
Tous les points de vente et les produits, tendances, meilleur acheteur, un **facteur saisonnier** sur 12 mois, une courbe de prix sur 30 jours et une vue « attendre ou vendre ». Les **grandes demandes** ont un bandeau, une étiquette et une alerte si tu as le produit en stock. La quantité que tu possèdes de chaque produit a sa colonne.

![Marché](docs/screenshots/09-market.png)

### Finances
Revenus et dépenses, et un **bilan mensuel** qui sépare le résultat d'exploitation des investissements (véhicules, bâtiments, terres) et du capital du prêt. Avec **Bank And Credit** : les prêts (taux, reste dû, prochain prélèvement, risque), le taux de la banque et ta capacité d'emprunt, et une alerte quand ton solde ne couvrira pas le prochain prélèvement. Des bulles d'aide expliquent chaque chiffre.

![Finances](docs/screenshots/10-finances.png)

### Contrats
Contrats disponibles et acceptés avec la récompense, le coût du matériel loué et le **net**, triables, avec le temps restant.

![Contrats](docs/screenshots/11-contracts.png)

### Alertes et notifications
Un journal des alertes encore vraies (récolte prête, herbes, pH bas, nourriture, eau ou paille basse, contrats qui expirent, carburant, silos presque pleins, usines arrêtées ou à sec, prélèvements de prêts, grande demande, pluie annoncée alors que des champs sont prêts, silo-couloir fermenté). Chaque règle a un interrupteur et un seuil ; le pH visé suit le type de sol de Precision Farming, et les herbes des champs récoltés ou vides ne sont signalées que si tu le demandes. Les seuils de stock d'une usine (ou d'une de ses entrées et sorties) peuvent être réglés pour cette usine seule. L'alerte **eau** ne concerne que les bâtiments avec une cuve que tu remplis à la main : avec l'eau automatique, rien ne peut manquer et rien n'est signalé. Tu peux **mettre une alerte en sourdine** de 1 à 30 jours de jeu ou ne plus surveiller un bâtiment ou une usine. Notifications Windows en option, regroupées quand plusieurs alertes arrivent ensemble.

![Alertes](docs/screenshots/12-alerts.png)

### Discord
En option, désactivé par défaut (Paramètres → Discord) : ton profil Discord montre la machine que tu conduis ou « À pied », la carte et les heures passées sur la partie, en alternance avec la date et la météo du jeu, et la durée de la session. Deux boutons mènent à Almanach et à son serveur d'aide ; le second peut être masqué ou remplacé par ton propre lien. Jamais d'argent, de prêt, de nom de joueur ni de fichier. Il faut l'application Discord de bureau ; tout disparaît quand le jeu est fermé. Sans le mod, quand Almanach lit une sauvegarde, l'affichage est réduit : la carte et les heures passées de la sauvegarde choisie, en alternance avec sa date dans le jeu, et le temps depuis que le jeu a été détecté, seulement quand FS25 tourne sur ce PC.

### Sauvegarde d'un serveur (SFTP / FTP)
Sans le mod, Almanach peut lire la sauvegarde de ton serveur de jeu (Paramètres → Source des données → Serveur) : ferme, véhicules, stockage, productions, animaux, marché, finances, contrats, champs, carte, travaux à faire et alertes. Il regarde sa date toutes les minutes et ne la télécharge que si elle a changé. Si le dossier de la partie est absent ou plus ancien que la dernière copie de secours du jeu (`savegameBackup`), il lit cette copie à la place et le dit. Il ne fait que lire, et seulement les fichiers dont il a besoin : quelques XML, puis les relevés du terrain (environ 20 Mo sur une carte de 2 km, seulement ceux qui ont changé) ; un compte en lecture seule suffit. Les contours et les surfaces des champs viennent de la carte installée sur ce PC : sans elle, ou sur la carte d'un DLC dont les fichiers sont chiffrés, l'état de chaque champ vient d'un seul point et aucun contour n'est dessiné. Les mauvaises herbes sont approchées, et avec Precision Farming seules les parcelles analysées montrent azote, pH et type de sol.

- **SFTP** (conseillé) : à la première connexion, tu vérifies l'empreinte de la clé du serveur avant que ton mot de passe soit envoyé. Si la clé change ensuite, la connexion est bloquée.
- **FTPS** : chiffrement explicite, avec un certificat reconnu ; un certificat auto-signé est refusé.
- **FTP** : possible, mais ton mot de passe circule en clair. Almanach n'y passe jamais de lui-même.

Le mot de passe est gardé par le gestionnaire d'identifiants de Windows, ou redemandé à chaque ouverture si tu préfères. L'hôte et le compte sont dans `settings.json`, jamais dans le texte du Diagnostic. Un mot de passe refusé n'est pas réessayé. L'identification par clé SSH et le FTPS implicite (port 990) ne sont pas gérés.

### Et aussi
- **Recherche avec `Ctrl+K`** depuis n'importe où : un numéro de champ, un nom de véhicule, un bâtiment, un contrat, un écran.
- **Apparence** dans Paramètres : quatre préréglages de couleurs (forêt, nuit, charbon, clair), un sélecteur pour chaque couleur avec son code hexadécimal, et un avertissement quand une combinaison est peu lisible.
- **Unités** : litres ou tonnes, prix au 1 000 L, à la tonne ou aux 100 kg (suit automatiquement un mod litres → tonnes).
- **Plein écran** avec F11 ou le bouton en haut à droite ; la fenêtre rouvre là où tu l'avais laissée (écran, taille, agrandie).
- **Diagnostic** dans Paramètres : version du mod, erreurs, mods détectés, temps par section, et un bouton qui copie tout pour un rapport de bug.

![Diagnostic](docs/screenshots/13-diagnostic.png)

## Installation

1. Ferme le jeu et lance **`Almanach-Setup.exe`** (sans droits administrateur). Il installe l'application, l'ajoute au menu Démarrer et copie le mod dans ton dossier de mods, même déplacé.
2. Lance le jeu, active le mod pour ta sauvegarde et charge-la. Le mod écrit ses fichiers au démarrage de la sauvegarde (une courte pause d'environ 4 secondes au clic sur « Démarrer ») puis les tient à jour pendant la partie.
3. Ouvre **Almanach** depuis le menu Démarrer.

À la première installation, l'installeur demande la langue (celle de Windows est proposée) ; tu peux la changer ensuite dans les Paramètres.

**Mises à jour** : l'application te signale une nouvelle version et l'installe en un clic, application et mod ensemble (ferme le jeu d'abord). Elle ne lance qu'un installeur signé avec la clé de mise à jour du projet. La recherche au démarrage se désactive dans Paramètres.

**Désinstallation** dans les Paramètres de Windows → Applications. Le mod est retiré aussi ; ton historique et tes réglages sont gardés, sauf si tu coches la case.

**Sans l'installeur** : copie `FS25_Almanach.zip` dans `Documents\My Games\FarmingSimulator2025\mods` (sans le renommer ni le décompresser) et lance `almanach.exe` d'où tu veux.

Les fichiers sont sur la page [Releases](https://github.com/DEV-Velris/Almanach/releases). Ils ne sont **pas signés** pour Windows : un avertissement SmartScreen peut s'afficher (Informations complémentaires → Exécuter quand même), une fois pour l'installeur, et Smart App Control bloque les programmes non signés tant qu'il est activé. Tu peux aussi les construire toi-même (voir plus bas).

## Réglages et fichiers

- Réglages de l'app et historique : `%APPDATA%\Almanach\` (`settings.json`, `saves\<carte>_<n>.sqlite` : un historique par sauvegarde, séparés).
- Sortie du mod : `Documents\My Games\FarmingSimulator2025\modSettings\FS25_Almanach\`.
- La seule chose que l'app écrit hors de son dossier : l'enregistrement d'une identité de notification Windows « Almanach » (`HKCU\Software\Classes\AppUserModelId\Almanach.Desktop`, utilisateur courant, sans droits administrateur) quand les notifications sont utilisées, envoyées via PowerShell ; le mot de passe de ton serveur de jeu dans le gestionnaire d'identifiants de Windows, si tu le fais retenir ; et, pendant une mise à jour, l'installeur téléchargé dans `%TEMP%\Almanach-update`.

## Performances

Le mod est conçu pour ne jamais se sentir : chaque section a son propre intervalle, une section qui dépasse 40 ms voit son intervalle doublé, et les lectures lourdes (échantillonnage du sol de Precision Farming) n'ont lieu que lorsqu'un menu est ouvert. Mesuré en jeu sur Le Mechet : 5 à 30 ms par passage pour les plus grosses sections, environ 3,7 s de travail concentrées sur l'écran « Démarrer » au début de la sauvegarde. Sur Catuaí, le balayage des plantations prend environ 10 ms par passage. Les temps par section sont dans `status.json` et dans la carte Diagnostic de l'app.

## Compatibilité

| Mod / fonction | État |
|---|---|
| Precision Farming | Lu en jeu (azote, pH, type de sol, rendement, taux de semis, état d'analyse). |
| Advanced Damage System (0.9.x) | État, statut et pannes découvertes. ADS 0.12 est géré dans le code mais **pas testé en jeu**. |
| Bank And Credit | Prêts, taux, capacité, prochain prélèvement (vérifié au centime sur un vrai prélèvement). |
| Mod litres → tonnes (`FS25_ChangeLiter2Tonnes`) | Détecté ; les unités le suivent. |
| GreatDemandNotification | Pas nécessaire : la grande demande est lue dans le jeu lui-même. |
| Multijoueur | **Expérimental et non testé.** Chaque joueur ferait tourner le mod et lirait sa propre ferme ; rien n'a encore tourné sur un serveur. |
| Autres cartes | Les données se lisent sur toutes les cartes. Vérifié en jeu sur **Le Mechet**, **Catuaí** (contours des champs, positions, fond, plantations de café) et **Kinlaig** (contours des champs, fond). Le fond des cartes de base et des cartes de mods est lu dans tes fichiers du jeu ; les DLC autres que Catuaí et Kinlaig n'ont pas de fond (voir *Fonds de carte*). Deutschland : les contours de ses champs n'ont jamais été exportés en jeu. |

## État du projet

Projet personnel, développé face à une seule sauvegarde (Le Mechet, solo) et essayé sur deux autres (Catuaí, Kinlaig). Attends-toi à des aspérités et [ouvre une issue](https://github.com/DEV-Velris/Almanach/issues) avec le texte du Diagnostic. Les seuils qui sont des hypothèses (par exemple le niveau de chaux sans Precision Farming) sont signalés dans le code et se règlent dans Paramètres quand ils ont un réglage.

## Contenu du dépôt

| Dossier | Contenu |
|---|---|
| `app/` | l'application Rust (`src/`, `assets/`, `Cargo.toml`) |
| `mod/FS25_Almanach/` | le mod du jeu (`Almanach.lua`, `modDesc.xml`, icône) |
| `installer/` | l'installeur Windows (NSIS) |
| `tools/` | `build_zip.py` (construit le zip du mod), `build_installer.sh` (empaquette l'installeur), `signing/` (signe une release pour la mise à jour), `test_farmexport*.py` (tests Lua avec un faux jeu), `make_logo.py` (logo et icônes) |
| `docs/screenshots/` | les images ci-dessus |

## Compilation

**Le zip du mod** (Python 3) :

```sh
python3 -I tools/build_zip.py        # crée mod/FS25_Almanach.zip
```

**L'application** (Rust stable) :

```sh
cd app
cargo build --release                 # Windows : target\release\almanach.exe
ALMANACH_TEST_DATA=<dossier de JSON exportés> cargo test --release
```

Le projet est compilé en croisé depuis Linux (`app/build.sh`, MinGW) par son auteur ; une compilation native sous Windows avec la chaîne GNU devrait fonctionner, mais n'a pas été essayée. Les fonds de carte de Catuaí et Kinlaig sont intégrés à l'exécutable en secours (`app/assets/*_map.png`).

Les tests Lua (`tools/test_farmexport.py`, `test_farmexport_mp.py`) demandent le paquet `lupa`.

**L'installeur** (NSIS 3), une fois l'exe et le zip du mod construits : `tools/build_installer.sh`. Pour la mise à jour depuis l'application, une release doit porter `Almanach-Setup.exe` et sa signature `.minisig` ([minisign](https://jedisct1.github.io/minisign/), voir `tools/signing/`). Un fork a besoin de sa propre clé (`PUBLIC_KEY` dans `app/src/update.rs`).

## Crédits

- Icônes : [Lucide](https://lucide.dev) (licence ISC, `app/assets/LUCIDE-LICENSE.txt`).
- Police : [Inter](https://rsms.me/inter/) (licence SIL Open Font 1.1, `app/assets/INTER-LICENSE.txt`).
- Interface : [egui / eframe](https://github.com/emilk/egui). Stockage : SQLite via `rusqlite`.
- Fonds de carte : recadrages des images d'aperçu des cartes *Catuaí* (extension Beans & Alpacas) et *Kinlaig* (extension Highlands Fishing) que GIANTS Software a publiées sur le blog de Farming Simulator, et qui appartiennent à GIANTS Software.

## Licence

Almanach est un logiciel libre, sous [licence publique générale GNU v3.0](LICENSE). Tu peux l'utiliser, le modifier et le partager, à condition de citer l'auteur, de garder la même licence et de publier le code source de tes modifications.

## Auteur

Velris

# Open Lighting Console

[![Release](https://img.shields.io/github/v/release/mikacousin/olc?include_prereleases)](https://github.com/mikacousin/olc/releases/latest) [![License](https://img.shields.io/github/license/mikacousin/olc?color=green)](https://github.com/mikacousin/olc/blob/master/COPYING)

[English](README.md)

Open Lighting Console (`olc`) est un logiciel Linux de conduite lumière pour le théâtre et le spectacle vivant, combinant un moteur `CoreEngine` découplé, la gestion de projecteurs asservis multi-paramètres, une ligne de commande inspirée d'ETC Eos et une interface GTK3.

**Version Bêta**

Fenêtre principale :
![Screenshot](../assets/olc.png?raw=true)

Console virtuelle :
![VirtualConsole](../assets/virtualconsole.png?raw=true)

Visualiseur 3D & Plan de feu CAD 2D (`olc-viz`) :
![olc-viz Scène 3D](../assets/olc_viz_3d.png?raw=true)
![olc-viz Plan 2D](../assets/olc_viz_2d.png?raw=true)

## Fonctionnalités

- **Moteur DMX multi-protocoles**
  - Configuration à chaud multi-univers en **Art-Net**, **sACN (E1.31)** et **Enttec DMX USB Pro / Mk2**, avec fusion **DMX-In HTP**.
  - Niveaux internes en flottants continus `[0.0..1.0]`, gestion des paramètres **8 / 16 / 24 bits** et gradateurs virtuels.
- **Projecteurs asservis, GDTF, Gobos & Colorimétrie**
  - Onglet **Fixture Library** avec éditeur de définitions, import **DIN SPEC 15800 (`.gdtf`)**, **Multipatch (`PatchPart`)** (two-fer / multi-dimmers), édition multi-projecteurs atomique et synchronisation à chaud du patch.
  - **Device Inspector** IFCB : encodeurs rotatifs Pan/Tilt 16 bits, pad 2D, `Home` / `Locate`, **GoboLibrary** (extraction Eos/GDTF, sélecteur multi-roues, gobos statiques) et sélecteur de couleur scientifique (solveurs additif NNLS et soustractif **CMY + CTO** Neugebauer/Bradford-LMS, diagramme **CIE 1931 xy**, polygone de gamut, teinte Duv et nuanciers **Lee / Rosco** avec calcul de Delta E).
- **Vues Live, Contextes d'édition & Restitution multi-séquences**
  - Trois modes d'affichage dans `LiveView` (**Compact**, **Summary+** et **Table** dépliable avec pastilles couleur temps réel), cinq modes de lecture (`Auto`, `Label`, `Ref`, `Percent`, `DMX`), filtres **Flexi** (`Patched`, `Active`, `Devices`, `Selected`, `Manual`) et contextes **`Live` / `Blind`** avec badges dynamiques.
  - **`PlaybackArbitrator`** (HTP/LTP + pile de priorités) avec onglet dédié **`Playbacks`**, séquence principale configurable, **Cue Parts** natifs (temps par paramètre et lignes pliables), modes **Tracking / Cue-Only**, **Move In Black (MIB)** anticipé, délais et temps IFCB avec compte à rebours temps réel, drapeaux `Block`/`Assert`, **Sneak** temporisé, **Park / Unpark** (circuits et adresses DMX) et **Channel / Address Check**.
- **Palettes, Presets, Groupes, Effets & Faders**
  - **Palettes IFCB** (`IP`, `FP`, `CP`, `BP`) et **Presets (`PR`)** avec modes **Selective / By-Type / Universal** (`S`/`T`/`U`), verrouillage `Lock`, propagation en cascade, rappel absolu, `Direct Select` et panneau Inspecteur pliable.
  - **Groupes** ordonnés avec rang de sélection (`#1`, `#2`, …), `Direct Select`, `Reverse`, `Sort` et commandes CLI complètes.
  - **Moteur d'effets** combinant **effets paramétriques** (10 modèles intégrés, aperçu Cairo 1D/2D, mode rapide 100 Hz) et **effets pas-à-pas** (éditeur GTK3, conversion de chasers Eos), overrides par cue, lecture multi-instances et bus **FX Masters** découplés (`Speed` / `Rate` / `Size`).
  - **Faders** multi-pages redimensionnables à chaud (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`), épinglage `Fix`, drapeaux `Solo`/`Swop`/`Inhibitive`/`Exclude Record`/`Lock`, cran magnétique central (`Shift` pour contourner) et 3 boutons contextuels (`Back`, `Pause`, `GO`/`Release`), plus éditeur de **Courbes** modernisé, historique **Undo/Redo** et persistance de l'espace de travail dans `.olc`.
- **Ligne de commande, Console Virtuelle & Interopérabilité**
  - Syntaxe **type ETC Eos** (parseur LL(1) : `LIVE`/`BLIND`, `LABEL`, `ASSERT`/`RELEASE`/`STOP`, `SEQ`, `PART`, `CUE`, `INDEPENDENT`) et **Console Virtuelle** pro refondue avec codes couleurs par rôle, miroir CLI, *scribble strips* colorés et affichage des raccourcis clavier (`F1`).
  - Import natif binaire **ETC Eos (`.esf3d` / `.esf2`)**, import **MVR (DIN SPEC 15801)** avec fusion intelligente (*smart merge*) et import/export **USITT ASCII / ETC Eos**.
  - Apprentissage **MIDI** simplifié (retour motorisé et écran Mackie LCD) et protocole **OSC** bidirectionnel pur Python (`asyncio`) avec **OSCQuery**, découverte **mDNS** et templates **TouchOSC** (`data/templates/touchosc/`).
- **Visualiseur 3D & Plan de feu CAD 2D (`olc-viz`)**
  - Application Rust découplée (`eframe` + `wgpu`) combinant un **visualiseur 3D** (HDR linéaire ACES Filmic + bloom, faisceaux volumétriques, 64 shadow maps, Focus 3D, optique réaliste gobos/iris/prisme/couteaux/halogène/strobes) et un **éditeur de plan CAD 2D** façon Vectorworks (rigging paramétrique, praticables, décors, A/V, accessoires trads, sous-couches DXF/DWG/PDF, export PDF/SVG/Focus Notes) synchronisés à 60 Hz via ZeroMQ avec Undo/Redo partagé.

## Utilisation

- [Présentation et documentation](https://mikacousin.github.io/olc/index.fr.html)
- [Manuel utilisateur (Français)](https://mikacousin.github.io/olc/doc.fr/)
- [User Manual (English)](https://mikacousin.github.io/olc/doc.en/)
- [Espace de discussion francophone](https://github.com/mikacousin/olc/discussions/categories/fran%C3%A7ais)

## Installation

### Paquets & Installeurs natifs

> Recommandé pour les utilisateurs finaux (aucune compilation ni outil développeur requis).

Plateforme | Paquet / Installeur
---------- | -------------------
Linux (Flatpak) | [![Flathub](https://img.shields.io/flathub/v/com.github.mikacousin.olc)](https://flathub.org/apps/details/com.github.mikacousin.olc)
Linux (Archlinux) | [![AUR](https://img.shields.io/aur/version/olc-git)](https://aur.archlinux.org/packages/olc-git)
Linux (`.AppImage`, `.deb`) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)
Windows (installeur `.exe`) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)
macOS (image `.dmg`) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)

Toute aide pour créer des paquets pour différentes distributions est bienvenue.

### Manuellement

> Si vous souhaitez contribuer ou compiler depuis git, installez depuis les sources.

#### Dépendances principales

- Python >= 3.10
- GTK3 >= 3.22
- GObject Introspection >= 1.35.0
- PyGObject (`python-gobject`) >= 3.29.1
- py3cairo (`python-cairo`)
- NumPy (`python-numpy`)
- SciPy (`python-scipy`)
- platformdirs (`python-platformdirs`)
- Charset Normalizer (`python-charset-normalizer`)
- ifaddr (`python-ifaddr`)
- mido & python-rtmidi (`python-mido`, `python-rtmidi`)
- pySerial (`python-pyserial`)
- pyzmq (`python-pyzmq`)
- Textual & Rich (`python-textual`, `python-rich` — requis pour `olc-monitor`)

#### Dépendances optionnelles

- **Import de projecteurs GDTF** : `pygdtf` (`pip install pygdtf`)
- **Découverte mDNS OSC / OSCQuery étendue** : `zeroconf` (un répondeur mDNS natif pur Python est intégré en repli)
- **Utilitaire graphique `sacn-monitor`** : GTK4 + libadwaita (`gtk4`, `libadwaita`)
- **Visualiseur 3D & Plan 2D `olc-viz`** : chaîne Rust (`cargo`, `rustc >= 1.85`) — contrôlée par l'option Meson `-Dviz=auto` (`enabled` / `disabled`)

#### Ubuntu / Debian

Installez les dépendances de compilation et d'exécution :
```bash
sudo apt install meson ninja-build gobject-introspection libgirepository1.0-dev libgtk-3-dev python3-gi python3-gi-dev python3-cairo-dev python3-gi-cairo gettext python3-numpy python3-scipy python3-platformdirs python3-charset-normalizer python3-ifaddr python3-mido python3-rtmidi python3-serial python3-zmq python3-textual python3-rich
```

Paquets optionnels (pour `sacn-monitor`, `zeroconf` et l'import `.gdtf`) :
```bash
sudo apt install gir1.2-gtk-4.0 gir1.2-adw-1 python3-zeroconf
pip install pygdtf
```

#### Construction à partir de git

```bash
git clone https://github.com/mikacousin/olc.git
cd olc
meson setup builddir --prefix=/usr/local
ninja -C builddir
sudo meson install -C builddir --no-rebuild
```

Types de build contrôlant l'optimisation Rust d'`olc-viz` :
- `-Dbuildtype=debug` *(par défaut)* : compilation incrémentale rapide pour le dev (`opt-level = 0`, dépendances en `-O2`)
- `-Dbuildtype=debugoptimized` : build dev optimisé (profil Cargo `dev-opt`)
- `-Dbuildtype=release` : version finale optimisée (`--release`, LTO `thin`, symboles strippés)

```bash
# Exemple : compilation release optimisée
meson setup builddir-release --prefix=/usr/local -Dbuildtype=release
ninja -C builddir-release
```

Pour exécuter le logiciel :
```bash
olc
```

#### Compilation et installation des binaires Rust (Cargo)

Le workspace Rust (`Cargo.toml` et `crates/` à la racine du dépôt) fournit la console/visualiseur unifiée (`olc`), le démon headless (`olcd`), le visualiseur autonome (`olc-viz`) et le banc de test DMX (`olc_bench`) :

```bash
# Lancer directement depuis les sources
cargo run -p olc-ui --bin olc
cargo run -p olc-ui --bin olc -- --mode viz --connect tcp://127.0.0.1:5555
cargo run -p olc-daemon --bin olcd
cargo run -p viz-app -- --demo

# Lancer le benchmark du moteur DMX Rust
cargo run --release -p olc-dmx --example olc_bench -- --max-universes 512

# Installer dans ~/.cargo/bin (par utilisateur, Windows / macOS / Linux)
cargo install --path crates/olc-ui --locked
cargo install --path crates/olc-daemon --locked
cargo install --path crates/viz-app --locked

# Installer à l'échelle du système sous Linux (/usr/local/bin)
cargo build --release --locked -p olc-ui -p olc-daemon -p viz-app
sudo install -Dm755 target/release/olc /usr/local/bin/olc
sudo install -Dm755 target/release/olcd /usr/local/bin/olcd
sudo install -Dm755 target/release/olc-viz /usr/local/bin/olc-viz

# Optionnel : générer les installeurs natifs localement (nécessite cargo-packager)
cargo packager --release
```

## Outils d'accompagnement

Open Lighting Console installe plusieurs utilitaires complémentaires et modèles de contrôle à distance en même temps que l'application principale :

- **`olc-viz`** (Visualiseur 3D & Plan de feu CAD 2D) : Visualiseur 3D temps réel et éditeur de plan de feu CAD 2D en Rust (`eframe` + `wgpu`) synchronisé avec OLC via ZeroMQ (voir [tools/olc-viz/README.md](tools/olc-viz/README.md)).
- **`olc-headless`** (Service headless) : Lance `CoreApplication`, `CoreEngine` et le serveur OSC en arrière-plan sans aucune dépendance graphique.
- **`olcd`** (Démon OLC) : Version minimale sans interface graphique exécutant `CoreEngine` avec des rampes de test DMX et un serveur OSC (**utilisée uniquement pour les tests actuellement**).
- **`olc-monitor`** (Moniteur OLC) : Tableau de bord temps réel en mode console (TUI) basé sur `textual` et `zmq` pour suivre en direct les canaux DMX et les statistiques de fréquence d'une instance `olc` ou `olcd`.
- **`sacn-monitor`** (Moniteur sACN) : Utilitaire graphique GTK4 / Adwaita permettant de surveiller passivement les flux réseau sACN (émetteurs actifs, priorités et grille d'intensité des 512 canaux).
- **`olc-bench`** (Banc de test OLC) : Outil de stress-test et de benchmark matériel simulant un nombre croissant d'univers DMX afin de déterminer la limite stable à 44 Hz (un équivalent natif Rust pour `olc-dmx` est aussi disponible via `cargo run --release -p olc-dmx --example olc_bench`).
- **Templates TouchOSC** : Layouts téléphone et tablette prêts à l'emploi (`OpenLightingConsole_Phone.tosc`, `OpenLightingConsole_Tablet.tosc`) dans `data/templates/touchosc/`, régénérables via `tools/generate_touchosc_templates.py`.

## Développement & Tests

```bash
# Vérification du formatage, du lint et du typage statique
ruff format --check src/ test/
ruff check src/ test/
ty check

# Lancer la suite de tests headless / Core
pytest -m "not gui"

# Lancer la suite complète des tests GUI GTK3 (sous Xvfb)
xvfb-run -a pytest --run-gui -m gui

# Vérification du formatage, Clippy et tests du workspace Rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test
```

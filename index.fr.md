[English](index.md)

# Open Lighting Console

[![Release](https://img.shields.io/github/v/release/mikacousin/olc?include_prereleases)](https://github.com/mikacousin/olc/releases/latest) [![License](https://img.shields.io/github/license/mikacousin/olc?color=green)](https://github.com/mikacousin/olc/blob/master/COPYING)

**Open Lighting Console (`olc`)** est un jeu d'orgue open source pour Linux conçu pour le théâtre, le spectacle vivant et l'éclairage multi-paramètres. Il associe un moteur temps réel sans interface (`CoreEngine` à 44 Hz), une ligne de commande inspirée d'ETC Eos, la gestion complète de projecteurs asservis et LED, des effets paramétriques et pas-à-pas, une interface graphique GTK3 et le visualiseur 3D / éditeur de plan CAD 2D `olc-viz`.

> - **[Consulter le manuel utilisateur en français](doc.fr/index.md)**
> - **[Read the English User Manual](doc.en/index.md)**

## Aperçu

### Fenêtre principale

![Fenêtre principale](pictures/main_window.png)

### Console virtuelle

![Console virtuelle](pictures/virtual_console.png)

### Visualiseur 3D & Plan de feu CAD 2D (`olc-viz`)

![olc-viz Scène 3D](pictures/olc_viz_3d.png)
![olc-viz Plan 2D](pictures/olc_viz_2d.png)

## Fonctionnalités principales

- **Moteur DMX multi-protocole 44 Hz (`CoreEngine`)** :
  - Sorties multi-univers configurables à chaud en **Art-Net**, **sACN (E1.31)** et **Enttec DMX USB Pro / Mk2**, avec fusion **HTP DMX-In** et courbes de gradation personnalisées.
  - Traitement interne flottant `[0.0..1.0]` avec résolution **8 / 16 / 24 bits** et gradateurs virtuels (*virtual dimmers*).
- **Projecteurs asservis, GDTF, Gobos et colorimétrie scientifique** :
  - Éditeur intégré **Fixtures Library** avec import **DIN SPEC 15800 (`.gdtf`)**, **Multipatch (`PatchPart`)**, édition multi-projecteurs atomique et synchronisation directe du patch (`Add Device`, `Fixture Exchange`, `Patch 1:1`).
  - **Device Inspector (IFCB)** doté d'encodeurs 16 bits `Pan` / `Tilt`, d'un pavé tactile XY, de `Align to Lead`, `Locate` / `Home`, de la **GoboLibrary** (extraction Eos/GDTF, multi-roues, gobos statiques) et d'un sélecteur colorimétrique **N-LED & CMY+CTO** (solveurs additif NNLS et soustractif Neugebauer/Bradford-LMS, diagramme **CIE 1931 xy**, teinte Duv, CCT et gélatines **Lee / Rosco** avec calcul de Delta E).
- **Vues Direct (`LiveView`), Contextes d'édition et Restitution multi-séquences** :
  - Trois mises en page `LiveView` (**Compact**, **Summary+**, **Table** dépliable avec pastilles couleur), cinq modes de lecture (`Auto`, `Label`, `Ref`, `Percent`, `DMX`), filtres Flexi (`All`, `Patched`, `Active`, `Devices`, `Selected`, `Manual`) et contextes **`Live` / `Blind`** avec badges dynamiques.
  - **`PlaybackArbitrator`** (HTP/LTP + pile de priorités) avec onglet dédié **`Playbacks`**, séquence principale configurable, **Cue Parts** natifs style Eos, modes **Tracking / Cue-Only**, anticipation **Move In Black (MIB)**, délais et temps **IFCB** avec compte à rebours temps réel, drapeaux `Block`/`Assert`, **Sneak** temporisé, **Park / Unpark** (circuits et adresses DMX) et **Channel / Address Check**.
- **Palettes, Presets, Groupes, Effets et Faders** :
  - **Palettes** par catégorie (`IP`, `FP`, `CP`, `BP`) et **Presets (`PR`)** avec modes **Selective / By-Type / Universal** (`S`/`T`/`U`), verrouillage `Lock`, propagation en cascade, rappel absolu, `Direct Select`, `Select Live` et panneau **Inspector** dépliable.
  - **Groupes** ordonnés avec badges d'ordre (`#1`, `#2`, …), `Direct Select`, `Reverse`, `Sort` et création/édition en ligne de commande.
  - **Moteur d'effets** combinant **effets paramétriques** (10 modèles intégrés, visualiseur Cairo 1D/2D, mode rapide 100 Hz) et **effets pas-à-pas** (éditeur GTK3, conversion de chasers Eos), overrides par cue, lecture multi-instances et bus **FX Masters** découplés (`Speed` / `Rate` / `Size`).
- **Surfaces de contrôle, Interopérabilité et `olc-viz` 3D/2D** :
  - **Ligne de commande LL(1)** style ETC Eos, raccourcis clavier complets, **Console virtuelle** pro (codes couleurs par rôle, miroir CLI, *scribble strips* colorés, calque `F1`) et **Faders** multi-pages (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`) avec verrouillage `Fix`, drapeaux `Solo`/`Swop`/`Lock` et cran magnétique central.
  - Format natif JSON `.olc`, import binaire **ETC Eos (`.esf3d` / `.esf2`)**, import **MVR (DIN SPEC 15801)** avec *smart merge*, import/export **USITT ASCII**, **Historique Undo/Redo** complet et sauvegarde de l'espace de travail.
  - Apprentissage **MIDI** simplifié avec retour motorisé et écran **Mackie LCD**, **OSC** bidirectionnel (`0.0–1.0`) avec **OSCQuery**, découverte **mDNS** et templates **TouchOSC**.
  - Suite d'outils compagnons : **`olc-viz`** (visualiseur 3D HDR `wgpu` et éditeur de plan CAD 2D via ZeroMQ 60 Hz, option Meson `-Dviz=auto`), `olc-headless`, `olcd`, `olc-monitor`, `sacn-monitor` et `olc-bench`.

---

## Installation

### Paquets (recommandé pour les utilisateurs)

| Distribution | Paquet |
| ------------ | ------ |
| Flatpak | [![Flathub](https://img.shields.io/flathub/v/com.github.mikacousin.olc)](https://flathub.org/apps/details/com.github.mikacousin.olc) |
| Arch Linux | [![AUR](https://img.shields.io/aur/version/olc-git)](https://aur.archlinux.org/packages/olc-git) |

### Compilation depuis les sources

#### Dépendances principales

- Python >= 3.10, GTK3 >= 3.22, GObject Introspection >= 1.35.0, PyGObject >= 3.29.1, py3cairo
- `numpy`, `scipy`, `platformdirs`, `charset-normalizer`, `ifaddr`, `mido`, `python-rtmidi`, `pyserial`, `pyzmq`
- `textual` et `rich` (requis par `olc-monitor`)
- **Optionnel** : `pygdtf` (import GDTF), `zeroconf` (découverte mDNS OSCQuery étendue), `gtk4` + `libadwaita` (pour `sacn-monitor`)

#### Ubuntu / Debian

```bash
sudo apt install meson ninja-build gobject-introspection libgirepository1.0-dev libgtk-3-dev python3-gi python3-gi-dev python3-cairo-dev python3-gi-cairo gettext python3-numpy python3-scipy python3-platformdirs python3-charset-normalizer python3-ifaddr python3-mido python3-rtmidi python3-serial python3-zmq python3-textual python3-rich
```

Paquets optionnels :

```bash
sudo apt install gir1.2-gtk-4.0 gir1.2-adw-1 python3-zeroconf
pip install pygdtf
```

#### Compilation et installation

```bash
git clone https://github.com/mikacousin/olc.git
cd olc
meson setup builddir --prefix=/usr/local
sudo ninja -C builddir install
olc
```

---

## Sommaire de la documentation

- **[Sommaire (Français)](doc.fr/index.md)**
- **[Table of Contents (English)](doc.en/index.md)**

## Licence

Open Lighting Console est distribué sous licence **GNU General Public License v3.0 (GPLv3)**. Voir le fichier [COPYING](https://github.com/mikacousin/olc/blob/master/COPYING).

[English](../doc.en/index.md) | [← Accueil](../index.fr.md)

# Manuel utilisateur — Open Lighting Console

Bienvenue dans le manuel de référence d'**Open Lighting Console (`olc`)**.

---

## Table des matières

### 1. Découverte & Interface
1. [Introduction](intro.md) — Présentation, principes fondamentaux (circuits, adresses, HTP/LTP, tracking) et modèle de couleurs de la console.
2. [Fenêtre principale & Vues Direct (`LiveView`)](general.md) — Barre d'en-tête, contexte `Live`/`Blind`, onglets déplaçables, modes d'affichage (`Compact`, `Summary+`, `Table`), modes de lecture, filtres Flexi et raccourcis clavier.
3. [Ligne de commande (`CLI`)](commandline.md) — Syntaxe inspirée d'ETC Eos, auto-complétion, sélections, niveaux, patch, palettes, effets, séquences, Check/Park/Sneak, `LABEL`/`ASSERT`/`RELEASE`/`STOP` et touches rapides.
4. [Fichiers, formats & import/export](files.md) — Format natif `.olc`, import ETC Eos `.esf3d`/`.esf2`, import MVR (DIN SPEC 15801) avec *smart merge*, import/export USITT ASCII et persistance de l'espace de travail.

### 2. Patch & Projecteurs intelligents
5. [Patch & Sorties DMX](patch.md) — Onglets `Patch` (`Add Device`, `Fixture Exchange`, `Patch 1:1`, Multipatch `PatchPart`, édition multi-projecteurs, gélatines, 3D & Focus) et `DMX Outputs`.
6. [Bibliothèque de projecteurs & GDTF](fixtures.md) — Onglet `Fixtures` : modes, canaux 8/16 bits, plages (*Channel Ranges*), profils colorimétriques d'émetteurs et import `.gdtf`.
7. [Inspecteur de projecteurs (`Device Inspector`)](device_inspector.md) — Contrôle IFCB des projecteurs asservis et LED : encodeurs Pan/Tilt 16 bits, pavé XY, sélecteur couleur N-LED & CMY+CTO (`CIE 1931 xy`, CCT/Duv, gélatines), `GoboLibrary` et `Beam`.

### 3. Construction & Effets
8. [Palettes & Presets](palettes.md) — Catégories `IP`, `FP`, `CP`, `BP` et `Presets (PR)`, modes `Selective`/`By-Type`/`Universal` (`S`/`T`/`U`), `Lock`, cascade, `Direct Select`, `Select Live` et panneau `Inspector`.
9. [Groupes](groups.md) — Sélections ordonnées sans niveau (`Direct Select`, `Select Live`, `Reverse`, `Sort`, badges d'ordre `#1`, `#2`, …).
10. [Effets paramétriques & pas-à-pas](effects.md) — Générateur paramétrique et pas-à-pas, 10 modèles intégrés, conversion chasers Eos, `Groups / Blocks / Wings / Axis° / Spread°`, visualiseur 1D/2D, overrides et FX Masters.
11. [Mémoires (`Cues`)](cues.md) — Onglet `Cues`, aperçu des niveaux, Cue Parts, création, édition directe, temps et liaison avec les séquences.

### 4. Restitution & Temps réel
12. [Séquences, Tracking & MIB](sequences.md) — Onglet `Sequences`, Cue Parts (badges `P`, lignes pliables), modes `Tracking` / `Cue-Only`, `MIB`, temps et délais IFCB, `Block`/`Assert`, `Channel Time` et suivi des effets (`FX`).
13. [Restitution multi-séquences (`Playbacks`)](playbacks.md) — Onglet `Playbacks`, `PlaybackArbitrator` (HTP/LTP + pile de priorités), `Set as Main`, `Release All`, options par séquence et suivi propriétaire en Live.
14. [Faders multi-pages](faders.md) — Onglet `Faders` : banques multi-pages (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`), épinglage `Fix`, drapeaux `Solo`/`Swop`/`Inhibitive`/`Lock`, cran magnétique central et 3 boutons contextuels.
15. [Courbes de gradation (`Curves`)](curves.md) — Onglet `Curves` : librairie repliable, types `Limit`, `Segments`, `Interpolate`, unités (`%` / `DMX`) et tableau de lecture échantillonné.
16. [Suivi des circuits (`Track Channels`)](track_channels.md) — Onglet `Track Channels` : historique pas-à-pas d'un ou plusieurs circuits dans la conduite avec couleurs de tracking.
17. [Indépendants (`Independents`)](independents.md) — Onglet `Independents` : 6 canaux libres (`knob` / `button`) indépendants des séquences et de la restitution principale.
18. [Console virtuelle (`Virtual Console`)](virtual_console.md) — Layout pro par rôle coloré, miroir CLI, touches `Live`/`Blind` et d'action, calque `F1`, 10 faders avec *scribble strips* colorés et apprentissage MIDI.

### 5. Préférences, Contrôle externe & Outils
19. [Historique (`Undo History`)](history.md) — Pile Annuler/Rétablir lisible avec nom d'action et détails.
20. [Préférences (`Preferences`)](settings.md) — Onglets `General`, `OSC`, `MIDI`, `Art-Net` et `Universes` (Enttec DMX USB Pro / Mk2, sACN, Art-Net).
21. [MIDI & Surfaces Mackie Control](midi.md) — Apprentissage MIDI, modes d'encodeurs rotatifs (`Relative 1`, `Relative 2`, `Mackie`, `Absolute`), retour motorisé et écran `MackieLCD`.
22. [OSC, OSCQuery & TouchOSC](osc.md) — Serveur `asyncio` sur port `7000`, découverte `mDNS`, abonnement dynamique Pub/Sub, modèles TouchOSC et référence complète des routes `/olc/*`.
23. [Outils compagnons & Architecture headless](tools.md) — `olc-headless`, `olcd`, `olc-monitor` (TUI ZeroMQ), `sacn-monitor` (GTK4), `olc-bench` et présentation `olc-viz`.
24. [Visualiseur 3D & Plan de feu CAD 2D (`olc-viz`)](olc_viz.md) — Visualiseur 3D HDR `wgpu` (faisceaux volumétriques, Focus 3D, optique réaliste) et éditeur de plan CAD 2D façon Vectorworks (rigging, praticables, décors, A/V, export PDF/SVG/Focus Notes).

---

*Manuel suivant : [1. Introduction →](intro.md)*

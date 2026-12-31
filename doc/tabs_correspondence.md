# Correspondance des onglets : Legacy Python/GTK3 vs. Nouveau Rust (`olc-ui`)

Ce document compare l'ensemble des onglets et vues de l'interface historique **Python/GTK3** (`src/core/tabs.py`, `src/gtk3/tabs_manager.py`) avec les panneaux (`PaneKind`) de la nouvelle interface unifiée **Rust** (`crates/olc-ui/src/workspace.rs`).

## Résumé

- **Version Legacy (Python/GTK3)** : **18 onglets** (2 onglets fixes par défaut : `channels`, `playback`, et 16 onglets dynamiques déclarés dans `Tabs.tabs`), plus 2 fenêtres/outils externes (`Virtual Console` en fenêtre GTK séparée, et `olc-viz` en application distincte).
- **Nouvelle version (Rust `olc-ui`)** : **22 types de panneaux** (`PaneKind`) tous dockables, divisibles en split horizontal/vertical et détachables en multi-écran (`+ Screen`).
- **Couverture** : **100 % des 18 onglets legacy** ont un équivalent complet dans la nouvelle version.

---

## 1. Tableau de correspondance (Legacy → Nouveau Rust)

| # | Onglet Legacy (`tab_name`) | Type Legacy | Fichier Legacy (`src/gtk3/`) | `PaneKind` Rust | Titre UI (EN / FR) | Fichier Rust (`crates/olc-ui/src/`) | Notes |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | `channels` | Fixe (`live`) | `window_channels.py`, `widgets/channels_view.py` | `PaneKind::LiveChannels` | `Live Channels` / `Circuits Live` | `views/live_channels/` | Parité complète (Flexi, `Compact`/`Summary+`/`Table`, `Auto`/`Label`/`Ref`/`%`/`DMX`) |
| 2 | `playback` | Fixe (`playback`) | `window_playback.py` | `PaneKind::CueList` | `Cue List` / `Liste de conduites` | `views/cuelist.rs` | Fusionné avec `sequences` dans `Cue List` (séquences, conduite, crossfade live, `Cue Channels Preview`) |
| 3 | `sequences` | Dynamique | `sequence.py` | `PaneKind::CueList` | `Cue List` / `Liste de conduites` | `views/cuelist.rs` | Fusionné avec `playback` en un panneau unifié |
| 4 | `patch_channels` | Dynamique | `patch_channels.py`, `patch_device.py` | `PaneKind::Patch` | `Patch` / `Patch` | `views/patch.rs` | Inclut tableau, multipatch, `DMX Matrix` 512 circuits et sélecteur de courbe |
| 5 | `fixtures` | Dynamique | `fixture_library.py` | `PaneKind::FixtureLibrary` | `Fixture Library` / `Bibliothèque` | `views/fixture_library.rs` | Inclut import GDTF, GDTF Share et `Custom Fixture Editor` |
| 6 | `palettes` | Dynamique | `palettes.py` | `PaneKind::Palettes` | `Palettes & Presets` / `Palettes & Presets` | `views/palettes.rs` | Direct Select `IP`/`FP`/`CP`/`BP`/`PR` + éditeur grille `Values` |
| 7 | `groups` | Dynamique | `group.py` | `PaneKind::Groups` | `Groups` / `Groupes` | `views/groups.rs` | Direct Select, renommage, édition par plages et réordonnancement |
| 8 | `device_inspector` | Dynamique | `device_inspector.py` | `PaneKind::DeviceInspector` | `Device Inspector` / `Inspecteur de projecteur` | `views/device_inspector.rs` | Pad Pan/Tilt, gobo/beam et banque dynamique d'encodeurs rotatifs IFCB |
| 9 | `faders` | Dynamique | `fader.py` | `PaneKind::Faders` | `Faders` / `Faders` | `views/faders.rs` | 10 faders vectoriels, pages, `FIX`/`FLASH`/`GO`/`||`/drapeaux (`INH`/`SOLO`/`LOCK`/`EXCL`/`GM`/`SWOP`) |
| 10 | `indes` | Dynamique | `independent.py` | `PaneKind::Independents` | `Independents` / `Indépendants` | `views/independents.rs` | Potentiomètres rotatifs et boutons indépendants du Grand Master / Blackout |
| 11 | `curves` | Dynamique | `curve.py` | `PaneKind::Curves` | `Curves` / `Courbes` | `views/curves.rs` | Éditeur vectoriel, presets, tableau `(X%, Y%)`, moniteur et `Apply to Selection` |
| 12 | `effects` | Dynamique | `effects.py` | `PaneKind::Effects` | `Effects` / `Effets` | `views/effects.rs` | Oscilloscope, Tap BPM, masters Rate/Size, pas à pas & édition de circuits |
| 13 | `track_channels` | Dynamique | `track_channels.py` | `PaneKind::TrackChannels` | `Track Channels` / `Suivi des circuits` | `views/track_channels.rs` | Matrice `Cue × Circuit` avec couleurs de tracking et édition en ligne |
| 14 | `channel_time` | Dynamique | `channel_time.py` | `PaneKind::ChannelTime` | `Channel Time` / `Temps par circuit` | `views/channel_time.rs` | Éditeur `Delay In` / `Time In` / `Delay Out` / `Time Out` par circuit |
| 15 | `playbacks` | Dynamique | `playbacks.py` | `PaneKind::Playbacks` | `Playbacks` / `Playbacks` | `views/playbacks.rs` | Vue d'ensemble des séquences, faders et effets actifs |
| 16 | `dmx_outputs` | Dynamique | `dmx_outputs.py` | `PaneKind::DmxOutputs` | `DMX Outputs` / `Sorties DMX` | `views/dmx_outputs.rs` | Configuration sACN / Art-Net / Enttec USB Pro et persistance `universes.json` |
| 17 | `history` | Dynamique | `history.py` | `PaneKind::History` | `Undo History` / `Historique d'annulation` | `views/history.rs` | Pile Undo/Redo cliquable |
| 18 | `settings` | Dynamique | `settings.py` | `PaneKind::Settings` | `Settings` / `Paramètres` | `views/settings.rs` | Onglets `General`, `DMX`, `OSC`, `MIDI` (avec MIDI Learn) |

---

## 2. Vues présentes dans le nouveau (`olc-ui`) mais absentes comme onglets en Legacy

Cinq panneaux de `olc-ui` n'existaient pas sous forme d'onglets dans `Tabs.tabs` en legacy :

| `PaneKind` Rust | Titre UI | Statut en Legacy | Évolution dans la version Rust |
| :--- | :--- | :--- | :--- |
| `PaneKind::ColorPicker` | `Color Picker` | Widget/popover intégré (`widgets/color_picker.py`) — pas d'onglet dédié | Promu en onglet à part entière (roue HSV, bande CCT, diagramme CIE 1931 dynamique par projecteur, gélatines Lee/Rosco/GAM/Apollo). |
| `PaneKind::VirtualConsole` | `Virtual Console` | Fenêtre GTK séparée (`virtual_console.py`) — pas un onglet du workspace | Intégré directement comme panneau dockable dans le workspace (sans ouvrir de fenêtre séparée ; les faders restent dans `PaneKind::Faders`). |
| `PaneKind::Viz3D` | `3D Visualizer` | Application externe (`tools/olc-viz`) | Intégré nativement dans `olc-ui` (`wgpu` 3D : scène, faisceaux, décors, ponts, pendrillons, ombres/bloom). |
| `PaneKind::Viz2D` | `2D Plan` | Application externe (`tools/olc-viz`) | Intégré nativement comme onglet CAD 2D dédié (`Select/Move` + Snap, `Focus/Aim`, `Measure`, `+ Truss`, `+ Focus Pt`, OIP, export PDF/SVG). |
| `PaneKind::Logs` | `Command Log` | **Inexistant** (aucun onglet dédié en legacy) | Nouvel onglet affichant le journal des commandes exécutées et des messages de statut de la console. |

---

## 3. Onglets présents en Legacy mais absents ou fusionnés dans le nouveau (`olc-ui`)

- **Aucun onglet fonctionnel legacy n'est manquant** dans la nouvelle version.
- **Seule fusion notable** : les deux onglets legacy `playback` (`window_playback.py`, vue principale de restitution) et `sequences` (`sequence.py`, gestion détaillée des conduites) ont été **regroupés en un seul panneau `PaneKind::CueList` (`Cue List`)**, qui réunit au même endroit le sélecteur de séquences, les contrôles de restitution, l'édition des conduites/parts, la barre de crossfade en direct et l'aperçu des circuits (`Cue Channels Preview`).

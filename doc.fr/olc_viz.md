[English](../doc.en/olc_viz.md) | [← Sommaire](index.md)

# 24. Visualiseur 3D & Plan de feu CAD 2D (`olc-viz`)

**`olc-viz`** est l'application compagnon de visualisation 3D et de dessin de plan de feu CAD 2D (façon Vectorworks) d'Open Lighting Console, écrite en Rust (`eframe` + `wgpu`) et synchronisée avec `olc` via ZeroMQ.

## Architecture & Synchronisation

- **Télémétrie DMX temps réel à 60 Hz** via ZeroMQ `PUB/SUB` (univers patchés et univers virtuels `viz_universe:*` pour les projecteurs non patchés du plan).
- **Commandes bidirectionnelles annulables** via `REQ/REP` : toute modification dans `olc-viz` (implantation, Focus 3D, structures, draperies, décors, accessoires, calques) passe par l'`ActionRegistry` d'OLC avec regroupement atomique `VizCommand::Batch` et **Undo/Redo partagé (`Ctrl+Z` / `Ctrl+Shift+Z`)**.
- **Mode autonome `--demo`** : lance `olc-viz --demo` sans instance OLC pour tester le rendu 3D et les outils CAD 2D.

## Vue Scène 3D

![olc-viz Scène 3D](../pictures/olc_viz_3d.png)

- **Pipeline HDR linéaire (`Rgba16Float`) + ACES Filmic** avec bloom Kawase à 4 niveaux et réglage d'exposition.
- **Faisceaux volumétriques par ray-marching** (`Off` / `Simple` / `Med` / `High`) avec *god rays*, diffusion de phase Henyey-Greenstein et suréchantillonnage bilatéral sensible à la profondeur.
- **Jusqu'à 128 projecteurs actifs et 64 *shadow maps* en cache** pour l'occlusion sur les décors et draperies.
- **Optique physique réaliste** :
  - Double roue de gobos avec rotation, flou optique par mipmaps et 11 gobos procéduraux (dont `Star` à 5 branches et `Dots`).
  - Ouverture d'**Iris** et multiplication de faisceau par **Prisme**.
  - **Couteaux** 4 lames sur découpes (mode `Beam` WYSIWYG ou mode `Handles` inversé à 180°) et réglage de netteté **`Edge`** (`Sharp` / `Soft`) directement sous `Zoom`.
  - **Volets** (*barndoors*) à coupe douce sur projecteurs traditionnels, inertie thermique du filament halogène, boost HDR transitoire LED et intégration sous-trame des strobes haute fréquence avec `StrobeDuration`.
- **Focus 3D** : cliquez sur le plateau ou un décor pour orienter les projecteurs sélectionnés en direct (cinématique inverse Pan/Tilt sur les asservis).
- **Navigation** : `ViewCube` orthographique/isométrique, sélection 3D des projecteurs, perches et draperies, et sélecteur de calque actif dans la barre supérieure.

## Éditeur de Plan CAD 2D

![olc-viz Plan 2D](../pictures/olc_viz_2d.png)

- **Jeux d'outils & Raccourcis** :
  - **Basic** : `V` Sélection/Déplacement, `M` Règle, `T` Cotations/Annotations (12 types de cotes, axes CL/PL/Ref et bulles), Pan/Zoom.
  - **Light / Rig / Stage / AV** : `I` Insérer projecteur (avec Symbol Selector), `P` Perche/Structure (droite, cerce courbe, pont/truss, échelle, pied/boom), `D` Draperie, `B` Décors/Volumes 3D, `InsertAV` (murs LED, écrans vidéo, line arrays, enceintes, retours), praticables/escaliers/rampes, `F` Focus, `N` Numérotation. `U` / `O` font défiler les modes ; `Alt` contourne temporairement l'aimantation OSnap.
- **Object Info Palette (OIP)** & **Onglets de navigation** (`Fixtures`, `Rig`, `Drapery`, `Focus Points`, `Scene Objects`, `Unplaced` avec auto-layout) :
  - Filtrage des accessoires compatibles selon le type de projecteur (`barndoors`, `iris`, `gobo_holder`, `top_hat`, `half_hat`, `color_frame`).
  - **Origine utilisateur `(0,0)`** persistante, **calques** de dessin, et **fonds de plan DXF/DWG/PDF/Image** calibrés avec OSnap.
  - **Gel Picker & Cut List** et empreintes de faisceaux 2D temps réel.

## Exports vectoriels

- Exports **SVG** et **PDF multi-pages** : échelles architecturales, cartouche, légende des projecteurs, liste de découpe gélatines (*Gel Cut List*), récapitulatif accessoires (*paperwork*), **Focus Notes**, calques imprimables, cotations, structures, praticables, A/V, draperies et empreintes GDTF 2D.

---

*Précédent : [23. Outils compagnons & Architecture headless](tools.md) — Retour : [Sommaire](index.md)*

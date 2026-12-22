[English](../doc.en/files.md) | [← Sommaire](index.md)

# 4. Fichiers, formats & import/export

Le sous-menu **File** (accessible via le bouton de menu de l'en-tête) centralise la gestion des conduites lumière :

- **New** : réinitialise le spectacle en cours (après confirmation si des modifications n'ont pas été enregistrées).
- **Open (`Ctrl+O`)** : ouvre un fichier de spectacle existant.
- **Save (`Ctrl+S`)** / **Save As (`Shift+Ctrl+S`)** : enregistre le spectacle courant au format natif `.olc`.
- **Import (`Shift+Ctrl+O`)** / **Export ASCII** : importe des fichiers `.olc`, **USITT ASCII**, **ETC Eos `.esf3d` / `.esf2`** ou **MVR (DIN SPEC 15801)**, et exporte au format texte **USITT ASCII**.

## Format natif `.olc`

Le fichier `.olc` repose sur une structure **JSON** complète qui sauvegarde sans perte l'intégralité de l'état de la console :

- **Patch & Univers** : circuits simples, projecteurs multi-paramètres, **Multipatch (`PatchPart`)**, profils personnalisés (*user fixtures*), gélatines, implantation 3D/structures/draperies/décors/AV et affectation des courbes de gradation.
- **Bibliothèque & Construction** : groupes ordonnés, palettes (`Intensity`, `Focus`, `Color`, `Beam` avec modes `S`/`T`/`U` et `Lock`), `Presets`, `GoboLibrary`, courbes (`Limit`, `Segments`, `Interpolate`), effets paramétriques et pas-à-pas.
- **Restitution** : séquences, étapes (*Steps*), mémoires (*Cues*), **Cue Parts**, références d'effets et de palettes dans les mémoires, temps séparés par famille (`Pos`, `Color`, `Beam`), temps individuels par circuit (`Channel Time`), mode `Tracking / Cue-Only` et `MIB`.
- **Surfaces & Workspace** : configuration multi-pages des faders (y compris épinglage `Fix` et drapeaux de protection), indépendants, affectations MIDI et disposition des onglets ouverts entre les deux volets.

## Import binaire natif ETC Eos (`.esf3d` / `.esf2`)

Import direct des fichiers binaires ETC Eos :
- Extrait le patch, le placement 3D, les angles de faisceau, les gélatines, la correspondance GDTF automatique et les images de gobos (`GoboLibrary`).
- Importe les palettes, mémoires, **Cue Parts**, drapeaux `Block`/`Assert`, notes de cues, courbes, submasters/faders, effets (y compris chasers pas-à-pas) ainsi que les décors et draperies Augment3d.

## Import MVR (DIN SPEC 15801)

Importe les fichiers **My Virtual Rig (`.mvr`)** issus de logiciels CAO/3D :
- Sélecteur unifié **Patch** (`Replace`, `Merge`, `Ignore`) : le **Smart Merge** rapproche les projecteurs existants par UUID, circuit ou adresse DMX (y compris les parties multipatch) tout en préservant le patch et les mémoires existantes.
- Détecte et importe automatiquement les décors 3D, perches/ponts/échelles, draperies, praticables, équipements A/V (murs LED, écrans, enceintes), focus points, et conserve l'état **placé / non placé** des projecteurs.

## Import & Export USITT ASCII (avec extensions ETC Eos)

L'import et l'export **USITT ASCII** assurent la compatibilité avec d'autres consoles de théâtre et prennent en charge les extensions **ETC Eos** :

- Circuits, intensités et temps de transfert de base.
- Définitions d'appareils (*personalities* Eos via `eos_devices`), palettes et presets.
- Courbes, submasters / faders, parties de mémoires (*Cue parts*), temps par famille IFCB et données d'effets (`eos_effects`).

---

*Précédent : [3. Ligne de commande (CLI)](commandline.md) — Suivant : [5. Patch & Sorties DMX →](patch.md)*

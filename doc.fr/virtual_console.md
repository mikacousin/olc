[English](../doc.en/virtual_console.md) | [← Sommaire](index.md)

# 18. Console virtuelle (`Virtual Console`)

La **Console virtuelle** (`Shift+Ctrl+C`) offre dans une fenêtre dédiée une surface de contrôle ergonomique synchronisée en temps réel avec l'état de la console, les faders, l'OSC et le MIDI :

![Console virtuelle](../pictures/virtual_console.png)

## Barre de titre & Miroir CLI

- **`Live` / `Blind` & `BLACKOUT`** : basculez le contexte d'édition depuis l'en-tête ou coupez immédiatement toute sortie DMX (`Shift+Ctrl+B`).
- **Miroir de ligne de commande (`Live >` / `Blind >`)** : affiche en direct la ligne de commande colorée dans la Console virtuelle.
- **Icône clavier (jaune lorsque active)** : affiche ou masque en permanence sur chaque touche l'aide des raccourcis clavier correspondants (également consultable ponctuellement en maintenant **`F1`**).
- **`MIDI`** : active ou quitte le mode d'apprentissage MIDI direct (*MIDI Learn*). Cliquez ensuite sur n'importe quel fader, rotatif ou bouton puis actionnez le contrôleur matériel correspondant pour les associer.

## Blocs fonctionnels (codes couleurs par rôle)

1. **Banc de Faders multi-pages** (gauche) :
   - **10 faders motorisables** avec ***scribble strips* colorés** (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`), affichage de niveau/BPM, cran magnétique central (`Shift` pour contourner), bouton `Flash` / `GO` et **bandeau de 3 boutons contextuels** (`Back`, `Pause`, `Release` ou raccourcis d'effets), encadrés par **`Page+` / `Page-`**.
   - *(Le Grand Master dédié a été supprimé : le `Main Fader` s'affecte librement à n'importe quel fader avec épinglage `Fix`.)*
2. **Restitution & Indépendants** (centre-gauche) :
   - **6 contrôles Indépendants** (rotatifs avec anneau d'état ambré + boutons poussoirs).
   - **Double crossfade manuel `A` / `B`** (montée bleue, descente rouge) et commandes principales : `Prev Cue`, `Next Cue`, `Pause`, `Go Back` et **`Go`**.
3. **Cue & System, Pavé numérique, Navigation & Attributs/Palettes** (droite) :
   - Regroupés par rôle coloré (`CUE & SYSTEM`, `KEYPAD & INTENSITY`, `LEVEL & NAV` avec croix directionnelle et molette, `ATTRIBUTES & PALETTES`) incluant `Part`, `Seq`, `Inde`, `Label`, `Assert`, `Release`, `Stop`, les filtres `LiveView` et les touches `IP`/`FP`/`CP`/`BP`/`Preset`.

---

*Précédent : [17. Indépendants (Independents)](independents.md) — Suivant : [19. Historique (Undo History) →](history.md)*

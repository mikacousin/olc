[English](../doc.en/faders.md) | [← Sommaire](index.md)

# 14. Faders multi-pages (`Faders`)

L'onglet **Faders** (`Shift+Ctrl+F`) permet de configurer les banques de **10 faders par page** affichées dans la Console Virtuelle, synchronisées en MIDI et en OSC :

![Onglet Faders](../pictures/faders.png)

## Navigation multi-pages

La barre supérieure commande le changement de page (le nombre total de pages et l'option *Skip empty fader pages* se règlent dans **Preferences → General**) :

- **`Page -` / `Page +`** : passe à la page précédente ou suivante.
- **Sélecteur numérique `Page <n> / <total>`** : accès direct à n'importe quelle page.

## Affectation d'un fader

Chaque emplacement affiche un bloc de configuration comprenant :

- **En-tête `Fader <N>` + bouton bascule `Fix`** : lorsque **`Fix`** est activé, l'affectation de ce fader reste **épinglée à l'identique à travers toutes les pages** (pratique pour garder le `Main Fader`, une façade ou un effet général toujours accessible).
- **Bouton Type** : choisit le rôle du fader :
  - *(vide)* : emplacement non assigné.
  - **`Preset`** : restitue un `Preset` enregistré (intensité HTP + paramètres).
  - **`Sequence`** : affecte une séquence auxiliaire (par exemple `2 : Mains`, `11 : Lat`).
  - **`Effect`** : pilote un effet en direct, avec choix de mode (**`Mode: Size`**, **`Mode: Rate`** ou **`Mode: Size+Rate`**) et portée de circuits.
  - **`FX Master`** : bus maître global découplé (**`Speed`**, **`Rate`** ou **`Size`**) pour les effets.
  - **`Main Fader`** : sert de général maître sur l'ensemble de la sortie (affectable sur n'importe quel fader).
- **Bouton Contenu** : sélectionne l'élément cible (`Preset`, `Sequence`, `Effect` ou `FX Master`).
- **Options de protection & comportement** (popover & badges) : **`Solo`**, **`Swop Protect`**, **`Inhibitive`**, **`Exclude Record`**, **`Exempt Grand Master`** et **`Lock`**.
- **Cran magnétique central & Bandeau contextuel** : les faders centrés (`Rate` / `FX Master`) accrochent légèrement à 50 % avec surbrillance visuelle (maintenir **`Shift`** pour contourner). Dans la Console Virtuelle, chaque fader dispose d'un *scribble strip* coloré et de 3 boutons contextuels (`Back`, `Pause`, `GO` / `Release` pour les séquences, ou raccourcis reset/vitesse pour les effets).

---

*Précédent : [13. Restitution multi-séquences (`Playbacks`)](playbacks.md) — Suivant : [15. Courbes de gradation (Curves) →](curves.md)*

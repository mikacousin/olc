[English](../doc.en/playbacks.md) | [← Sommaire](index.md)

# 13. Restitution multi-séquences (`Playbacks`)

Open Lighting Console permet d'exécuter plusieurs séquences (conduites) simultanément grâce au **`PlaybackArbitrator`** et à l'onglet dédié **`Playbacks`** :

![Onglet Playbacks](../pictures/playbacks.png)

## `PlaybackArbitrator` (HTP / LTP & Pile de priorités)

Chaque séquence du spectacle est arbitrée en temps réel par `PlaybackArbitrator` :

- **Intensité (HTP)** : le niveau le plus élevé l'emporte (*Highest Takes Precedence*) entre toutes les séquences actives, presets et faders.
- **Paramètres non-intensité (LTP)** : la dernière commande l'emporte (*Latest Takes Precedence*) avec gestion d'une **pile de priorités** configurable par séquence.
- **Suivi du propriétaire en Live** : `LiveView` identifie en permanence quelle séquence ou quel fader détient la valeur active de chaque circuit.
- **Fondu de relâchement progressif** : lors d'un `Release`, les circuits détenus par la séquence reviennent en fondu vers l'état sous-jacent.

## L'onglet `Playbacks`

L'onglet **`Playbacks`** centralise l'état de toutes les séquences du spectacle :

- **`+ New Sequence`** : crée une nouvelle séquence auxiliaire (également possible en CLI via `RECORD SEQ <n>`).
- **`Active Only`** : filtre l'affichage sur les séquences en cours d'exécution.
- **`Set as Main`** : définit n'importe quelle séquence comme **séquence principale (`Main Playback`)**, pilotée par les touches principales `Go` / `Go Back` / `Pause` et la ligne de commande.
- **Colonnes du tableau** : `Seq`, `Role` (`MAIN`, affectation fader `P1-F2`), `Name`, `Cue -> Next`, `State` (`ACTIVE`, `IDLE`), `Progress`, `Fader`, `Priority` et `Channels`.
- **Barre de transport** : boutons `Go`, `Go Back`, `Pause`, `Assert` et `Release` agissant directement sur la séquence sélectionnée.

## Options par séquence & Liaison Faders

- Toute séquence peut être affectée à un ou plusieurs **Faders** (type `Sequence`), dotés de 3 boutons contextuels (`Back`, `Pause`, `GO` / `Release`) dans la Console Virtuelle.
- La ligne de commande permet de gérer et piloter les séquences : `LABEL SEQ 2 "Mains"`, `SEQ 2 ASSERT`, `SEQ 2 RELEASE`, `SEQ 2 STOP`.

---

*Précédent : [12. Séquences, Tracking & MIB](sequences.md) — Suivant : [14. Faders multi-pages →](faders.md)*

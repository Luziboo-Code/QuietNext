<h1 align="center">QuietNext</h1>

<p align="center">
  <b>Notes et base de connaissances natives, locales d’abord.</b><br>
  Un espace de travail dessiné nativement avec Rust + GPUI : documents en texte riche, Markdown, tables de données, tableaux blancs, calendrier et rappels réunis sur votre ordinateur.
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · Français
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="Dernière version"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Windows, macOS, Linux">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="Licence MIT"></a>
</p>

---

## Présentation

QuietNext est une application de notes locale d’abord, dessinée nativement avec **Rust + GPUI**. Documents en texte riche, Markdown, tables de données, tableaux blancs, calendrier et rappels partagent un même espace de travail, et tout est enregistré sur votre ordinateur.

Aucun compte, aucun accès réseau par défaut, ni Electron ni WebView. Chaque dossier de la barre latérale est un vrai dossier du disque, et chaque document est un fichier que vous pouvez sauvegarder et synchroniser séparément.

## Fonctionnalités

- **Écriture** : documents en texte riche et Markdown côte à côte : titres, listes, tâches, citations, encadrés, colonnes, tableaux, blocs de code, formules LaTeX, images, pièces jointes et couvertures. Raccourcis Markdown et menu d’insertion `/`.
- **Assistant IA** : panneau à droite pour dialoguer, polir et réécrire. Il peut citer le document ouvert et le texte sélectionné, charger des compétences `SKILL.md` et insérer la réponse au curseur. Une réponse qui atteint la limite de longueur continue d’elle-même.
- **Quotidien** : le bouton **Quotidien** de la barre d’accueil affiche en plein écran une phrase ou une note du jour ; cela se règle dans Réglages › Quotidien.
- **Tables de données** : vues table, tableau Kanban, galerie et chronologie, propriétés et types de champs personnalisés, import et export CSV.
- **Tableaux blancs** : tableau basé sur Excalidraw, en bloc dans une page ou en fichier `.excalidraw` indépendant.
- **Aperçu des pièces jointes** : les PDF sont rendus entièrement par le moteur PDF de Windows, les documents Office utilisent les vignettes du système.
- **Organisation et synchronisation** : dossiers réels et imbriqués ; synchronisation WebDAV ou S3 (envoi, réception, bidirectionnelle et automatique toutes les cinq minutes) ; les conflits peuvent garder les deux côtés, préférer cet ordinateur, préférer le cloud ou laisser gagner le plus récent.
- **Écraser le cloud / cet ordinateur** : remplace le cloud par cette bibliothèque, ou cette bibliothèque par le cloud. Les deux demandent confirmation et font une sauvegarde avant.
- **Documents en double** : Réglages › Documents › Documents en double trouve les documents de même titre et de même texte, garde le plus ancien de chaque groupe et déplace le reste dans la corbeille.
- **Chiffrement, ouverture aléatoire, calendrier, interface multilingue et thèmes intégrés ou personnels.**

## Téléchargement

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| Plateforme | Paquet | Configuration requise |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 ou ultérieur |
| macOS | Compiler depuis les sources | macOS 13 ou ultérieur |
| Linux | Compiler depuis les sources | Bureau x86_64 moderne |

## Données et confidentialité

- La bibliothèque se trouve dans `Documents/QuietNext` par défaut et peut être changée au premier lancement.
- Les métadonnées, l’historique des versions et la configuration de synchronisation vivent dans `.quiet/` dans la bibliothèque.
- Aucune télémétrie, aucun envoi du contenu des documents.
- Les identifiants WebDAV et S3 restent sur cet ordinateur.

## Développement

```sh
git clone https://github.com/Luziboo-Code/QuietNext.git
cd QuietNext
cargo build --release --bin QuietNext
```

```sh
scripts/check.sh
cargo test --bin QuietNext
cargo clippy --all-targets -- -D warnings
```

Voir [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) et [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

Le code est publié sous [MIT](LICENSE). Le code, les polices et les icônes tiers sont listés dans [THIRD_PARTY.md](THIRD_PARTY.md). Certaines icônes et ressources de marque sont hors licence MIT ; lisez ce fichier avant toute redistribution.

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
